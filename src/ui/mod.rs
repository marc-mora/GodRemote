//! Interfaz gráfica: árbol de equipos, pestañas y diálogos.

mod about_view;
pub mod activity_view;
pub mod auth_extras;
pub mod backdrop_view;
pub mod bitwarden_view;
pub mod browser_view;
pub mod cast_view;
mod changed_key_view;
pub(crate) mod chrome;
mod connect_all_view;
mod console_view;
mod containers_view;
pub mod copy_tasks_view;
mod crash_view;
mod credentials_view;
pub mod dashboard_view;
pub mod desktop_view;
mod detach;
mod diagnostics_view;
pub mod editor;
pub mod file_diff_view;
pub mod fleet_view;
pub mod folder_editor;
pub mod follow_view;
mod ftp_ui;
mod greeting_view;
mod highlight_view;
pub mod history_view;
mod host_combo;
mod hosts_bulk;
mod inventory_view;
mod keepalive_view;
pub mod keepass_view;
mod keymap_view;
pub mod keys_view;
mod launch_view;
mod links_view;
pub mod macros_view;
pub mod main_window;
mod menu_bar;
mod menu_editor;
mod modal;
mod net_profile_view;
mod notes_view;
/// Campos numéricos con flechas para subir y bajar (en vez del
/// `DragValue` de egui a secas).
pub mod number;
mod old_algorithms_view;
mod option_key_view;
pub mod os_unlock_view;
pub mod palette_view;
mod paste_relay;
pub mod pasted_key;
mod presentation_view;
pub mod probe;
mod refocus;
mod refused;
mod root_files;
pub mod server_bar;
mod settings_save;
pub mod settings_view;
mod sftp_link;
mod sftp_outage;
pub mod sftp_view;
mod share_view;
mod startup;
mod status_bar;
mod sync_view;
mod system_notice_view;
mod tab_strip;
pub mod tags_view;
mod temp_connect;
pub mod term_drop;
pub mod term_integration_view;
mod term_tools;
pub mod text_editor;
mod text_highlight;
pub mod themes_view;
pub mod titlebar;
pub mod tmux_view;
pub mod transfer_view;
mod tree_look_view;
pub mod triggers_view;
pub mod tunnels_view;
mod type_password;
mod update_view;
#[cfg_attr(not(feature = "aviso-versiones"), path = "updater_view/none.rs")]
mod updater_view;
pub mod util;
mod vault_lock_view;
pub mod vault_view;
pub mod watch_view;
mod whats_new_view;
mod wol_view;
mod workspaces_view;
pub mod xwindows_view;

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use egui::{Color32, RichText};
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::damaged;
use crate::desktop::DesktopBackend;
use crate::i18n::tr;
use crate::macros::MacroStore;
use crate::model::{AuthMethod, Node, Protocol, Session, Tree};
use crate::old_algorithms::Notes;
use crate::sftp::SftpSource;
use crate::ssh::{Credentials, Endpoint, PromptRequest, Prompter, SecretAnswer, SshHandle, Waker};
use crate::terminal::{
    ConnState, INITIAL_COLS, INITIAL_ROWS, TermBackend, TermInput, TerminalView,
};
use crate::theme::{Settings, ThemeStore};
use crate::theme::{ok_color, warn_color};
use crate::tunnel_manager::{RunState, RunningTunnel, TunnelStore};
use crate::tunnels::TunnelStatus;
use crate::vault::Vault;
use crate::{mark, trf};
use desktop_view::{DesktopState, DesktopView};
use editor::{EditorResult, SessionEditor};
use fleet_view::{FleetRequest, FleetWindow};
use folder_editor::{FolderEditor, FolderResult};
use keys_view::KeysWindow;
use macros_view::{MacroRequest, MacrosWindow};
use palette_view::{Command, Palette, PaletteAction, PaletteItem, PaletteResult};
use server_bar::ServerBarWindow;
use settings_view::{ProxyVault, SettingsWindow};
use sftp_outage::{Line, countdown_ui, next_attempt};
use sftp_view::{Place, SftpState, SftpView};
use themes_view::ThemesWindow;
use transfer_view::{TransferRequest, TransferWindow};
use tunnels_view::{TunnelRequest, TunnelView, TunnelsWindow};

enum TabKind {
    Terminal(Box<TerminalView>),
    Sftp(Box<SftpView>),
    /// Escritorio remoto integrado (RDP o VNC).
    Desktop(Box<DesktopView>),
    /// Editor de un fichero remoto.
    Editor(Box<text_editor::TextEditorView>),
    /// Un fichero del que se va viendo lo que se le añade («📜 Seguir»).
    Follow(Box<follow_view::FollowView>),
    /// Dos ficheros comparados lado a lado («🔍 Comparar ficheros»).
    Diff(Box<file_diff_view::DiffView>),
    /// Las novedades de la versión.
    WhatsNew(Box<whats_new_view::WhatsNewView>),
}

struct Tab {
    id: u64,
    title: String,
    /// Sesión de origen (para reconectar o abrir SFTP); `None` = shell local.
    session: Option<Session>,
    kind: TabKind,
    /// Reconexión automática en marcha (la de los terminales; un explorador
    /// lleva la suya: véase `sftp_outage`).
    reconnect: Option<Reconnect>,
    /// Pestaña de terminal de la que procede (una vista SFTP abierta
    /// sobre su conexión), para seguir su carpeta.
    follows: Option<u64>,
    /// Ha recibido salida mientras no se veía.
    unseen: bool,
    /// Ha sonado la campana mientras no se veía.
    rang: bool,
    /// El usuario le ha puesto nombre: se conserva al reabrirla.
    renamed: bool,
    /// Es la pantalla del servidor X integrado.
    x_server: bool,
    /// Ha saltado un disparador (o ha terminado una orden larga) sin verse.
    alert: Option<term_tools::TabAlert>,
}

/// Pestañas que se han pedido cerrar y tienen sesiones conectadas: se
/// pregunta antes.
struct PendingClose {
    ids: Vec<u64>,
    /// Títulos de las que siguen conectadas.
    live: Vec<String>,
    /// Título de la primera, y los ficheros que tienen con cambios sin subir.
    title: String,
    unsent: Vec<sftp_view::Unsent>,
    /// El botón «Cancelar» ya tiene el foco.
    focused: bool,
}

/// Acción pedida desde el menú contextual de una pestaña.
enum TabAction {
    Rename(usize),
    Duplicate(usize),
    /// Abrir otra consola por su misma conexión (véase `console_view`).
    Console(usize),
    MoveFirst(usize),
    MoveLast(usize),
    Close(usize),
    CloseOthers(usize),
    CloseRight(usize),
    /// Llevarla a su propia ventana (véase `detach`).
    Detach(usize),
    /// Abrir SFTP sobre su conexión SSH (véase `tab_strip::offers_sftp`).
    OpenSftp(usize),
    /// Abrir el navegador tunelizado del equipo de la pestaña.
    Browser(usize),
    /// Dejar de seguir el fichero de la pestaña, sin cerrarla (véase
    /// `follow_view`).
    StopFollow(usize),
    /// Cerrar su conexión y volver a abrirla en la misma pestaña (véase
    /// `tab_strip::offers_reconnect`).
    Reconnect(usize),
}

/// Reconexión automática de un terminal cuya conexión se cayó.
struct Reconnect {
    /// Intentos hechos hasta ahora.
    attempt: u32,
    /// Cuándo toca el siguiente intento; `None` si hay uno en curso.
    next: Option<Instant>,
}

/// Un túnel del gestor en marcha y, si su conexión se cayó, sus reintentos.
struct TunnelRun {
    running: RunningTunnel,
    retry: Option<Reconnect>,
}

impl TunnelRun {
    /// Se está volviendo a conectar, o le toca dentro de un momento. (Con los
    /// intentos gastados ya no: lo que queda es el fallo.)
    fn retrying(&self) -> bool {
        self.retry.as_ref().is_some_and(|retry| {
            retry.next.is_some() || matches!(self.running.state, RunState::Connecting(_))
        })
    }
}

/// Espera antes de cada intento de reconexión, en segundos.
const RECONNECT_DELAYS: [u64; 6] = [2, 5, 10, 20, 30, 60];

fn reconnect_delay(attempt: u32) -> Duration {
    Duration::from_secs(RECONNECT_DELAYS[(attempt as usize).min(RECONNECT_DELAYS.len() - 1)])
}

/// Trae la ventana al frente. A una minimizada, el foco solo no la trae. Y en
/// Wayland, donde ni se sabe ni se puede, al menos pide atención.
fn bring_to_front(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().minimized) != Some(false) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
            egui::UserAttentionType::Informational,
        ));
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
}

/// Un corte de red merece reintentar. Un fallo de autenticación o de
/// confianza en el servidor no: repetirlo no lo arregla y varios intentos
/// fallidos seguidos pueden bloquear la cuenta.
fn worth_retrying(error: &str) -> bool {
    crate::ssh::worth_retrying(error)
}

/// Pestañas abiertas, para reabrirlas al arrancar.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedTabs {
    #[serde(default, rename = "pestanas")]
    pub tabs: Vec<SavedTab>,
    #[serde(default, rename = "activa")]
    pub active: usize,
}

/// Una pestaña que se puede reabrir (al arrancar, o desde un espacio de
/// trabajo: [`crate::workspaces`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedTab {
    /// Sesión del árbol; `None` es un terminal local.
    #[serde(rename = "sesion")]
    pub session: Option<Uuid>,
    /// `terminal`, `sftp`, `ftp`, `escritorio` o `seguir`.
    #[serde(rename = "tipo")]
    pub kind: String,
    /// Fichero de una pestaña que lo necesita (un fichero seguido), o la
    /// carpeta del servidor en la que estaba un explorador.
    #[serde(default, rename = "ruta", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// La carpeta de este equipo que enseñaba un explorador, si no era la
    /// personal.
    #[serde(
        default,
        rename = "carpeta_local",
        skip_serializing_if = "Option::is_none"
    )]
    pub local_path: Option<String>,
    /// Nombre que le puso el usuario, si la renombró.
    #[serde(default, rename = "titulo", skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Un terminal con tmux: la sesión en la que estaba (se vuelve a ella)
    /// o «no», si se eligió no usarlo.
    #[serde(
        default,
        rename = "tmux",
        deserialize_with = "crate::tmux::lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub tmux: Option<crate::tmux::Mode>,
    /// Un explorador con otro servidor en su panel izquierdo: ese equipo.
    #[serde(
        default,
        rename = "panel_izquierdo",
        skip_serializing_if = "Option::is_none"
    )]
    pub left: Option<Uuid>,
    /// Y la carpeta suya que se veía.
    #[serde(
        default,
        rename = "carpeta_izquierda",
        skip_serializing_if = "Option::is_none"
    )]
    pub left_path: Option<String>,
    /// Iba suelta, en su propia ventana (véase `detach`).
    #[serde(default, rename = "suelta", skip_serializing_if = "std::ops::Not::not")]
    pub detached: bool,
    /// El fichero se seguía como root: vuelve parado, hasta que se pida.
    #[serde(
        default,
        rename = "como_root",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub as_root: bool,
}

enum VaultDialog {
    Unlock {
        password: String,
        error: Option<String>,
        focus: bool,
    },
    Create {
        password: String,
        confirm: String,
        error: Option<String>,
    },
    Change {
        password: String,
        confirm: String,
        error: Option<String>,
    },
}

enum ActivePrompt {
    HostKey {
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
        reply: Option<oneshot::Sender<bool>>,
    },
    /// Un servidor que no enseña la clave guardada (véase
    /// `changed_key_view`).
    ChangedKey(changed_key_view::Question),
    Secret {
        title: String,
        message: String,
        echo: bool,
        allow_save: bool,
        value: String,
        save: bool,
        focused: bool,
        reply: Option<oneshot::Sender<Option<SecretAnswer>>>,
    },
}

impl ActivePrompt {
    /// La clave desconocida por la que pregunta, y de qué equipo es.
    fn unknown_key(&self) -> Option<(&str, u16, &str, &str)> {
        match self {
            ActivePrompt::HostKey {
                host,
                port,
                algorithm,
                fingerprint,
                ..
            } => Some((host, *port, algorithm, fingerprint)),
            _ => None,
        }
    }

    /// Se confía o no en la clave de `answered`: si esta pregunta es por la
    /// misma del mismo equipo, ya está contestada. (Varios equipos que se abren
    /// a la vez y pasan por un salto nuevo preguntan todos por él.)
    fn answer_alike(&mut self, answered: &ActivePrompt, trusted: bool) {
        let key = self.unknown_key();
        if key.is_some()
            && key == answered.unknown_key()
            && let ActivePrompt::HostKey { reply, .. } = self
            && let Some(reply) = reply.take()
        {
            let _ = reply.send(trusted);
        }
    }

    /// Lo mismo con una clave que se acaba de aceptar en lugar de otra.
    fn answer_changed_key(&mut self, accepted: &crate::changed_key::Change) {
        if let ActivePrompt::ChangedKey(question) = self
            && question.is_about(accepted)
        {
            question.answer(true);
        }
    }

    /// La conexión que preguntaba ya no existe (p. ej. se cerró la pestaña).
    fn abandoned(&self) -> bool {
        match self {
            ActivePrompt::HostKey { reply, .. } => reply.as_ref().is_none_or(|r| r.is_closed()),
            ActivePrompt::ChangedKey(question) => question.abandoned(),
            ActivePrompt::Secret { reply, .. } => reply.as_ref().is_none_or(|r| r.is_closed()),
        }
    }
}

/// Las preguntas de las conexiones, en el orden en que han llegado.
#[derive(Default)]
struct Prompts {
    waiting: VecDeque<ActivePrompt>,
    /// Cuántas se han ido ya.
    gone: u64,
}

impl Prompts {
    fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// La ventana de la que va delante. Cada una tiene la suya: si una se quita
    /// sola con una contraseña a medio escribir, la siguiente espera su turno
    /// (véase `modal::turn`) en vez de quedarse con el resto.
    fn window(&self) -> egui::Id {
        egui::Id::unique(("ssh_prompt", self.gone))
    }

    fn next(&mut self) -> Option<ActivePrompt> {
        self.gone += 1;
        self.waiting.pop_front()
    }

    /// Quita las de delante que ya no espera nadie.
    fn skip_abandoned(&mut self) {
        while self.waiting.front().is_some_and(ActivePrompt::abandoned) {
            self.next();
        }
    }
}

enum TreeAction {
    Select(Uuid),
    Connect(Uuid),
    OpenAs(Uuid, Protocol),
    /// Abrir una sesión RDP con el cliente integrado (`true`) o el externo.
    OpenRdp(Uuid, bool),
    Edit(Uuid),
    Duplicate(Uuid),
    Delete(Uuid),
    NewSession(Option<Uuid>),
    /// Crear varios equipos pegando una lista (véase `hosts_bulk`).
    NewFromList(Option<Uuid>),
    /// Copiar un equipo al portapapeles como orden `ssh`.
    CopyAsSsh(Uuid),
    NewFolder(Option<Uuid>),
    RenameFolder(Uuid),
    /// Ejecutar una orden en los equipos de una carpeta.
    RunOnFolder(Uuid),
    /// Conectar con todos los equipos de una carpeta (véase
    /// `connect_all_view`).
    ConnectAll(Uuid),
    /// Abrir el panel de estado de los equipos de una carpeta.
    Dashboard(Uuid),
    /// Abrir los contenedores de un equipo SSH.
    Containers(Uuid),
    /// Diagnóstico de conexión de un equipo.
    Diagnose(Uuid),
    /// Encender un equipo apagado (Wake-on-LAN).
    WakeOnLan(Uuid),
    /// Leer las notas de un equipo (véase `notes_view`).
    Notes(Uuid),
    /// Abrir el navegador tunelizado de un equipo SSH.
    Browser(Uuid),
    Move(Uuid, Option<Uuid>),
    /// Favoritos, recientes y vistas guardadas (lo de arriba del árbol).
    Organizer(tags_view::Action),
    /// Carpetas de inventario: crearlas, cambiar su fuente, actualizarlas.
    Inventory(inventory_view::Action),
    /// Soltar lo arrastrado en el árbol y el color de carpetas y equipos.
    Look(tree_look_view::Action),
}

struct RdpPrompt {
    session: Session,
    password: String,
    save: bool,
    focused: bool,
}

impl RdpPrompt {
    /// La casilla de guardar la contraseña. No se ofrece con la de una
    /// conexión temporal ni con la de una credencial, que no se guardan
    /// desde aquí.
    fn save_row(&mut self, ui: &mut egui::Ui, vault_open: bool) {
        if !self.session.can_save_secrets() {
            return;
        }
        if vault_open {
            ui.checkbox(&mut self.save, tr("Guardar en el baúl cifrado"));
        } else {
            ui.weak(tr("Baúl bloqueado: no se guardará."));
        }
    }
}

pub struct App {
    rt: tokio::runtime::Runtime,
    waker: Waker,
    tree: Tree,
    vault: Option<Vault>,
    vault_dialog: Option<VaultDialog>,
    tabs: Vec<Tab>,
    active: usize,
    next_tab_id: u64,
    /// El canal de las preguntas. Lo que abre el usuario no lo usa tal cual,
    /// sino por `asker` (véase `changed_key_view`).
    prompter: Prompter,
    /// Se está abriendo algo que no ha pedido nadie (véase `by_itself`).
    on_its_own: bool,
    prompt_rx: Receiver<PromptRequest>,
    prompts: Prompts,
    notice_tx: Sender<(String, bool)>,
    notice_rx: Receiver<(String, bool)>,
    selected: Option<Uuid>,
    filter: String,
    editor: Option<SessionEditor>,
    /// Ficha de una conexión temporal (véase `temp_connect`).
    temp_connect: Option<temp_connect::TempConnect>,
    /// Ventana de «Crear varios de una lista…» (véase `hosts_bulk`).
    hosts_bulk: Option<hosts_bulk::BulkHosts>,
    /// Ventana con las notas de un equipo (véase `notes_view`).
    notes_window: Option<notes_view::NotesWindow>,
    folder_editor: Option<FolderEditor>,
    confirm_delete: Option<Uuid>,
    rdp_prompt: Option<RdpPrompt>,
    keys_window: Option<KeysWindow>,
    themes: ThemeStore,
    settings: Settings,
    /// Modo claro u oscuro del sistema, para el tema automático.
    system_theme: crate::system_theme::Watcher,
    /// Nombre del tema que está aplicado (`None`: hay que volver a aplicarlo).
    applied_theme: Option<String>,
    /// Prueba de arranque (captura y cierre), si se ha pedido.
    probe: Option<probe::StartupProbe>,
    /// Aviso de versión nueva.
    updates: crate::update_check::UpdateCheck,
    /// La descarga y la instalación de esa versión (véase `updater_view`).
    update: updater_view::UpdateUi,
    themes_window: Option<ThemesWindow>,
    server_bar_window: Option<ServerBarWindow>,
    settings_window: Option<SettingsWindow>,
    transfer_window: Option<TransferWindow>,
    macros: MacroStore,
    macros_window: Option<MacrosWindow>,
    /// Macro recién grabada, a la espera de nombre.
    recorded_macro: Option<RecordedMacro>,
    snippet_prompt: Option<SnippetPrompt>,
    /// Espacio disponible para el contenido de una pestaña (en puntos).
    content_size: egui::Vec2,
    /// Avisos de la barra de estado, por turnos (véase `status_bar`).
    notices: status_bar::Notices,
    quick_connect: String,
    broadcast: Broadcast,
    split: SplitView,
    /// Pestaña cuyo título se está editando: identificador, texto y si el
    /// campo ya tiene el foco.
    tab_rename: Option<(u64, String, bool)>,
    /// Pestaña que se está arrastrando para cambiarla de sitio.
    tab_drag: Option<u64>,
    /// Pestañas guardadas en disco la última vez.
    saved_tabs: SavedTabs,
    /// Pestañas por reabrir al arrancar (cuando el baúl ya esté resuelto).
    pending_restore: Option<SavedTabs>,
    /// Túneles guardados del gestor y los que están en marcha.
    tunnel_store: TunnelStore,
    tunnel_runs: HashMap<Uuid, TunnelRun>,
    /// Los ajustes que han cambiado y están por guardar.
    settings_unsaved: settings_save::Unsaved,
    tunnels_window: Option<TunnelsWindow>,
    /// Faltan por iniciar los túneles marcados para arrancar solos.
    pending_autostart: bool,
    /// Paleta de órdenes, si está abierta.
    palette: Option<Palette>,
    /// Ventana para ejecutar una orden en varios equipos.
    fleet_window: Option<FleetWindow>,
    /// Panel de estado de los equipos de una carpeta.
    dashboard_window: Option<dashboard_view::DashboardWindow>,
    /// Copias programadas de carpetas (véase `copy_tasks_view`): su
    /// ventana y las pasadas en marcha.
    copy_tasks_window: Option<copy_tasks_view::CopyTasksWindow>,
    copy_runs: HashMap<uuid::Uuid, copy_tasks_view::CopyRun>,
    /// Ficheros del servidor que se vigilan (véase `watch_view`): la lista,
    /// su ventana y las miradas en marcha.
    watched: crate::sftp::watch::Watchlist,
    watch_window: Option<watch_view::WatchWindow>,
    watch_runs: watch_view::WatchRuns,
    /// Contraseñas guardadas que lo que se conecta solo ya no vuelve a probar.
    refused: refused::Refused,
    /// Visor de lo guardado en el baúl.
    vault_window: Option<vault_view::VaultWindow>,
    /// Última vez que el usuario tocó el teclado o el ratón.
    last_activity: Instant,
    /// Última vez que se pintó la ventana (véase `keepalive_view`), y la hora
    /// de egui en ese fotograma: mientras sea la misma no ha empezado otro.
    painted_at: Instant,
    painted_time: Option<f64>,
    /// Lo que va con su reloj ya ha empezado (véase `startup`).
    clocks_started: bool,
    /// Conexiones que esperan a que se desbloquee el baúl (usan una
    /// credencial guardada: véase `credentials_view`).
    after_unlock: Vec<credentials_view::AfterUnlock>,
    /// Proxy de salida que está en vigor ahora mismo.
    applied_proxy: Option<crate::proxy::ProxyConfig>,
    /// Perfiles de red (véase `net_profile_view`): su ventana, el perfil que
    /// está en vigor (`None`: aún no se ha puesto ninguno), quien mira la red
    /// y lo último que se vio de ella.
    net_profiles_window: Option<net_profile_view::ProfilesWindow>,
    applied_net_profile: Option<Option<uuid::Uuid>>,
    net_detector: crate::net_profile::Detector,
    net_signals: Option<crate::net_profile::Signals>,
    /// Lo que un perfil de red puso en el buscador del árbol, para poder
    /// quitarlo al cambiar de perfil (nunca lo que escriba el usuario), y
    /// dónde se buscan sus palabras.
    net_filter: Option<(String, crate::tags::Scope)>,
    /// El campo de texto en el que se estaba al apuntar los nombres de la red
    /// (véase `net_profile_view::learn_names`).
    net_writing: Option<egui::Id>,
    pending_close: Option<PendingClose>,
    /// Pestaña que se ha pedido reconectar desde su menú y tiene la sesión
    /// viva: se pregunta antes (véase `tab_strip::PendingReconnect`).
    pending_reconnect: Option<tab_strip::PendingReconnect>,
    /// Últimas pestañas cerradas, de la más vieja a la más reciente, para
    /// volver a abrirlas (véase `tab_strip::ClosedTab`).
    closed: tab_strip::Closed,
    /// Lo que se ha soltado sobre la pestaña de un terminal y se está
    /// subiendo a su equipo (véase `term_drop`).
    uploads: term_drop::Uploads,
    /// Se ha pedido salir con sesiones vivas; `Some(true)` cuando el botón
    /// «Cancelar» de la pregunta ya tiene el foco.
    pending_quit: Option<bool>,
    /// El usuario ha confirmado que quiere salir.
    quit_confirmed: bool,
    /// Servidor X integrado (arranca con la primera aplicación gráfica).
    xhost: Arc<crate::xhost::XHost>,
    /// Ventanas nativas de sus aplicaciones, si van sueltas.
    x_windows: xwindows_view::XWindowsView,
    /// Tamaño que pide la pestaña del servidor X y desde cuándo: se aplica
    /// cuando deja de cambiar.
    x_resize: Option<((u32, u32), Instant)>,
    /// Disparadores y demás herramientas de los terminales.
    term_tools: term_tools::TermTools,
    /// Sincronización de la configuración con los demás equipos.
    sync: sync_view::SyncUi,
    /// Carpetas de equipos publicadas para compañeros y las que se siguen.
    shares: share_view::ShareUi,
    /// Favoritos, recientes y vistas guardadas del árbol.
    org: tags_view::Organizer,
    /// Preguntas de los editores de ficheros remotos.
    editors: text_editor::EditorUi,
    /// Bases de KeePass de las que salen contraseñas.
    keepass: keepass_view::KeePassUi,
    /// Sesión de Bitwarden de la que salen contraseñas (se bloquea con el
    /// baúl y al cerrar).
    bitwarden: bitwarden_view::BitwardenUi,
    /// Desbloquear el baúl con el sistema (llavero, Windows Hello…).
    os_unlock: os_unlock_view::OsUnlockUi,
    /// Lo que se pide desde fuera (línea de órdenes y enlaces).
    launch: launch_view::LaunchUi,
    /// La felicitación de Navidad y de Año Nuevo (véase `greeting_view`).
    greeting: greeting_view::GreetingView,
    /// Carpetas de inventario: su estado y lo que se les está preguntando.
    inventory: inventory_view::InventoryUi,
    /// Ventanas de contenedores y las pestañas abiertas dentro de ellos.
    containers: containers_view::ContainersUi,
    /// Las consolas que comparten conexión (véase `console_view`).
    families: console_view::Families,
    /// Espacios de trabajo: conjuntos de pestañas con nombre.
    workspaces: workspaces_view::WorkspacesUi,
    /// Diagnósticos de conexión abiertos.
    diagnostics: diagnostics_view::DiagnosticsUi,
    /// Cómo se dejó la ventana principal, para abrirla igual.
    main_window: main_window::MainWindow,
    /// Pestañas sueltas, cada una en su propia ventana.
    detach: detach::DetachUi,
    /// Navegadores tunelizados abiertos, por equipo (véase
    /// [`crate::browser`]).
    browsers: HashMap<Uuid, browser_view::BrowserRun>,
    /// Perfiles de navegador de conexiones temporales ya cerradas que se
    /// están borrando (véase [`crate::browser::discard`]).
    discarding: Vec<std::thread::JoinHandle<()>>,
    /// Avisos del sistema operativo: lo que hay que recordar entre
    /// fotogramas (véase `system_notice_view`).
    os_notices: system_notice_view::NoticesUi,
    /// Informes de las veces que GodRemote se cerró solo (véase
    /// `crash_view`).
    crashes: crash_view::CrashUi,
    /// Lo que está pasando ahora mismo, todo junto, y su panel (véase
    /// `activity_view`).
    activity: crate::activity::Registry,
    activity_window: Option<activity_view::ActivityWindow>,
    /// «Conectar con todos»: su lista y la tanda en marcha.
    connect_all: connect_all_view::ConnectAllUi,
    /// Las novedades de la versión que aún no han salido (véase
    /// `whats_new_view`).
    whats_new: whats_new_view::WhatsNewUi,
}

/// Vista dividida: varios terminales a la vez, en mosaico.
struct SplitView {
    enabled: bool,
    /// Mostrar todos los terminales abiertos (también los que se abran).
    all: bool,
    /// Pestañas elegidas, por identificador (si no son todos).
    chosen: std::collections::BTreeSet<u64>,
    /// Columnas del mosaico; 0 = las que mejor cuadren.
    columns: usize,
}

impl Default for SplitView {
    fn default() -> Self {
        Self {
            enabled: false,
            all: true,
            chosen: Default::default(),
            columns: 0,
        }
    }
}

impl SplitView {
    fn includes(&self, tab: u64) -> bool {
        self.enabled && (self.all || self.chosen.contains(&tab))
    }
}

/// Columnas y filas de un mosaico de `count` terminales. `columns` es la
/// preferencia del usuario (0 = automático).
fn split_grid(count: usize, columns: usize) -> (usize, usize) {
    let count = count.max(1);
    let columns = if columns == 0 {
        (count as f64).sqrt().ceil() as usize
    } else {
        columns
    }
    .clamp(1, count);
    (columns, count.div_ceil(columns))
}

/// Como máximo, estos terminales a la vez: más no caben con un tamaño útil.
const MAX_TILES: usize = 16;

/// Difusión: lo que se escribe en un terminal se repite en otros.
struct Broadcast {
    enabled: bool,
    /// A todos los terminales abiertos (también a los que se abran después).
    all: bool,
    /// Pestañas elegidas, por identificador (si no es a todos).
    chosen: std::collections::BTreeSet<u64>,
}

impl Default for Broadcast {
    fn default() -> Self {
        Self {
            enabled: false,
            all: true,
            chosen: Default::default(),
        }
    }
}

impl Broadcast {
    /// `true` si la pestaña participa en la difusión.
    fn includes(&self, tab: u64) -> bool {
        self.enabled && (self.all || self.chosen.contains(&tab))
    }
}

/// Snippet a la espera de los valores de sus preguntas.
struct SnippetPrompt {
    id: Uuid,
    name: String,
    /// Pregunta → respuesta (empieza con el valor por defecto).
    answers: Vec<(String, String)>,
    focused: bool,
}

struct RecordedMacro {
    name: String,
    bytes: Vec<u8>,
    focused: bool,
}

/// Los ajustes, para trabajar con ellos (véase [`crate::damaged`]).
fn load_settings() -> Settings {
    damaged::read_partly(&crate::paths::settings_file(), Settings::read).unwrap_or_default()
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, rt: tokio::runtime::Runtime) -> Self {
        // Windows Hello tiene que atarse a la ventana de GodRemote.
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::Win32(window) = handle.as_raw()
            {
                crate::os_unlock::set_window(window.hwnd.get());
            }
        }
        // Lo primero: mira qué ficheros hay, antes de que se escriba ninguno.
        let whats_new = whats_new_view::WhatsNewUi::load();
        let themes = ThemeStore::load(&crate::paths::themes_dir());
        let mut settings = load_settings();
        settings.fix_themes(|name| themes.exists(name));
        let ctx = cc.egui_ctx.clone();
        let waker: Waker = Arc::new(move || ctx.request_repaint());
        // Se pregunta ya al sistema si está en claro u oscuro, para no
        // arrancar con un tema y cambiar al momento.
        let system_theme = crate::system_theme::Watcher::start(waker.clone());
        let system_dark = if settings.theme_auto {
            system_theme.dark()
        } else {
            None
        };
        let applied_theme = settings.active_theme(system_dark).to_string();
        if let Some(theme) = themes.get(&applied_theme) {
            theme.apply(&cc.egui_ctx);
        }
        crate::highlight::set(&settings.highlight);
        crate::terminal::set_link_click(settings.link_click);
        crate::terminal::set_paste_guard(settings.confirm_paste);
        crate::terminal::set_integration(&settings.term_integration);
        crate::terminal::set_images(settings.term_images);
        // El doble clic se mide entre fotogramas: con el margen habitual de
        // los sistemas (medio segundo) no se pierde si uno tarda en pintarse.
        cc.egui_ctx
            .options_mut(|o| o.input_options.max_double_click_delay = 0.5);
        // «Pegar» en las pestañas sueltas y en las aplicaciones X.
        cc.egui_ctx.add_plugin(paste_relay::PasteRelay::default());
        modal::watch(&cc.egui_ctx);
        // Con la prueba de arranque no se consulta nada fuera.
        let updates = crate::update_check::UpdateCheck::start(
            rt.handle(),
            settings.check_updates,
            std::env::var_os(probe::ENV).is_none(),
            waker.clone(),
        );
        let (update, tabs_before) =
            updater_view::UpdateUi::start(rt.handle(), &settings, waker.clone());
        // Para que un aviso del escritorio que se pulse despierte a la
        // ventana (véase `crate::system_notice`).
        crate::system_notice::install(waker.clone());
        let xhost = crate::xhost::XHost::new(rt.handle().clone(), waker.clone());
        xhost.configure(settings.x_server.embedded, settings.x_server.listen_local);
        crate::xhost::install(xhost.clone());
        let (prompt_tx, prompt_rx) = std::sync::mpsc::channel();
        let (notice_tx, notice_rx) = std::sync::mpsc::channel();

        let tree = damaged::open(&crate::paths::sessions_file(), Tree::load);
        let saved_tabs: SavedTabs = std::fs::read(crate::paths::state_file())
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let restore_tabs = settings.restore_tabs && !saved_tabs.tabs.is_empty();
        let vault_dialog = if Vault::exists(&crate::paths::vault_file()) {
            VaultDialog::Unlock {
                password: String::new(),
                error: None,
                focus: true,
            }
        } else {
            VaultDialog::Create {
                password: String::new(),
                confirm: String::new(),
                error: None,
            }
        };

        Self {
            rt,
            term_tools: term_tools::TermTools::new(&settings, &tree),
            prompter: Prompter::new(prompt_tx, waker.clone()),
            on_its_own: false,
            waker,
            tree,
            vault: None,
            vault_dialog: Some(vault_dialog),
            tabs: vec![],
            active: 0,
            next_tab_id: 1,
            prompt_rx,
            prompts: Prompts::default(),
            notice_tx,
            notice_rx,
            selected: None,
            filter: String::new(),
            editor: None,
            temp_connect: None,
            hosts_bulk: None,
            notes_window: None,
            folder_editor: None,
            confirm_delete: None,
            rdp_prompt: None,
            keys_window: None,
            themes,
            settings,
            system_theme,
            applied_theme: Some(applied_theme),
            probe: probe::StartupProbe::from_env(),
            updates,
            update,
            themes_window: None,
            server_bar_window: None,
            settings_window: None,
            transfer_window: None,
            macros: damaged::open(&crate::paths::macros_file(), MacroStore::load),
            macros_window: None,
            recorded_macro: None,
            snippet_prompt: None,
            content_size: egui::vec2(1024.0, 700.0),
            notices: Default::default(),
            quick_connect: String::new(),
            broadcast: Broadcast::default(),
            split: SplitView::default(),
            tab_rename: None,
            tab_drag: None,
            // (Las de antes de actualizar, aunque el ajuste esté apagado.)
            pending_restore: tabs_before.or_else(|| restore_tabs.then(|| saved_tabs.clone())),
            saved_tabs,
            tunnel_store: damaged::open(&crate::paths::tunnels_file(), TunnelStore::read),
            tunnel_runs: HashMap::new(),
            settings_unsaved: Default::default(),
            tunnels_window: None,
            pending_autostart: true,
            palette: None,
            fleet_window: None,
            dashboard_window: None,
            copy_tasks_window: None,
            copy_runs: HashMap::new(),
            watched: damaged::read_partly(
                &crate::paths::watched_file(),
                crate::sftp::watch::Watchlist::read,
            )
            .unwrap_or_default(),
            watch_window: None,
            watch_runs: Default::default(),
            refused: Default::default(),
            vault_window: None,
            last_activity: Instant::now(),
            painted_at: Instant::now(),
            painted_time: None,
            clocks_started: false,
            after_unlock: vec![],
            applied_proxy: None,
            net_profiles_window: None,
            applied_net_profile: None,
            net_detector: Default::default(),
            net_signals: None,
            net_filter: None,
            net_writing: None,
            pending_close: None,
            pending_reconnect: None,
            closed: Default::default(),
            uploads: Default::default(),
            pending_quit: None,
            quit_confirmed: false,
            xhost,
            x_windows: Default::default(),
            x_resize: None,
            sync: sync_view::SyncUi::new(),
            shares: share_view::ShareUi::new(),
            org: tags_view::Organizer::load(),
            editors: Default::default(),
            keepass: Default::default(),
            bitwarden: Default::default(),
            os_unlock: os_unlock_view::OsUnlockUi::new(&cc.egui_ctx),
            launch: Default::default(),
            greeting: greeting_view::GreetingView::new(crate::paths::greeting_file()),
            inventory: inventory_view::InventoryUi::new(),
            containers: Default::default(),
            families: Default::default(),
            workspaces: workspaces_view::WorkspacesUi::load(),
            diagnostics: Default::default(),
            main_window: main_window::MainWindow::open(cc),
            detach: Default::default(),
            browsers: HashMap::new(),
            discarding: vec![],
            os_notices: Default::default(),
            crashes: Default::default(),
            activity: Default::default(),
            activity_window: None,
            connect_all: Default::default(),
            whats_new,
        }
    }

    fn notify(&mut self, msg: impl Into<String>, is_error: bool) {
        self.notices.push(msg.into(), is_error);
    }

    fn save_tree(&mut self) {
        if let Err(e) = self.tree.save(&crate::paths::sessions_file()) {
            self.notify(
                trf!(
                    "No se pudieron guardar las sesiones: {error}",
                    error = format!("{e:#}")
                ),
                true,
            );
        }
    }

    fn creds_for(&self, session: &Session) -> Credentials {
        Self::creds_with(session, self.vault.as_ref())
    }

    /// Los secretos con los que se conecta una sesión, sea cual sea su
    /// protocolo: los del baúl, si está abierto, y los que lleva consigo una
    /// conexión temporal, que mandan.
    fn creds_with(session: &Session, vault: Option<&Vault>) -> Credentials {
        let mut creds = match vault {
            Some(v) => {
                let mut creds = Credentials {
                    password: v.get(&session.password_key()).map(str::to_string),
                    passphrase: v.get(&session.passphrase_key()).map(str::to_string),
                    private_key: None,
                    totp: crate::totp::stored(session, v),
                };
                // El único secreto de una credencial guardada es la
                // passphrase con clave privada y, si no, la contraseña.
                if session.credential.is_some() {
                    if session.protocol.is_ssh() && session.auth == AuthMethod::Key {
                        creds.password = None;
                    } else {
                        creds.passphrase = None;
                    }
                }
                // La clave privada pegada sale del baúl en memoria: no se
                // escribe en disco ni pasa por la línea de órdenes.
                if let Some(id) = session.key_credential {
                    creds.private_key = crate::credentials::private_key(v, id).map(str::to_string);
                }
                creds
            }
            None => Credentials::default(),
        };
        // Una conexión temporal lleva sus secretos consigo, solo en memoria.
        if let Some(secrets) = &session.secrets {
            for (field, value) in [
                (&mut creds.password, &secrets.password()),
                (&mut creds.passphrase, &secrets.passphrase),
                (&mut creds.private_key, &secrets.private_key),
            ] {
                if !value.is_empty() {
                    *field = Some(value.clone());
                }
            }
            if secrets.totp.is_some() {
                creds.totp = secrets.totp.clone();
            }
        }
        creds
    }

    fn store_secrets(&mut self, mut secrets: Vec<(String, String)>) {
        // Solo los de lo que existe en el árbol.
        secrets.retain(|(key, _)| {
            key.split('/')
                .next()
                .and_then(|id| Uuid::parse_str(id).ok())
                .is_some_and(|id| self.tree.find(id).is_some())
        });
        if secrets.is_empty() {
            return;
        }
        let Some(vault) = &mut self.vault else {
            // (Se ha bloqueado mientras se conectaba.)
            let locked = tr("La contraseña no se ha guardado: el baúl está bloqueado");
            return self.notify(locked, true);
        };
        let mut error = None;
        for (key, value) in secrets {
            if let Err(e) = vault.set(&key, &value) {
                error = Some(trf!(
                    "No se pudo guardar en el baúl: {error}",
                    error = format!("{e:#}")
                ));
            }
        }
        match error {
            Some(e) => self.notify(e, true),
            None => self.notify(tr("Credencial guardada en el baúl"), false),
        }
    }

    fn push_tab(&mut self, title: String, session: Option<Session>, kind: TabKind) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab {
            id,
            title,
            session,
            kind,
            reconnect: None,
            follows: None,
            unseen: false,
            rang: false,
            renamed: false,
            x_server: false,
            alert: None,
        });
        self.active = self.tabs.len() - 1;
    }

    /// Cadena de saltos SSH de una sesión, con los secretos de cada salto.
    /// `None` si la conexión es directa.
    fn route_for(&self, session: &Session) -> Result<Option<Endpoint>, String> {
        let hops = self.tree.jump_path(session)?;
        Ok(Endpoint::route(hops.into_iter().map(|mut hop| {
            crate::credentials::fill_username(&mut hop, self.vault.as_ref());
            let creds = self.creds_for(&hop);
            (hop, creds)
        })))
    }

    /// Reúne lo necesario para conectar por SSH: secretos de la sesión y de
    /// cada salto (bastión) de su cadena.
    fn endpoint_for(&self, session: &Session) -> Result<Endpoint, String> {
        let mut session = session.clone();
        crate::credentials::fill_username(&mut session, self.vault.as_ref());
        session.old_algorithms = self.tree.old_algorithms(&session);
        let session = &session;
        Ok(Endpoint {
            session: session.clone(),
            creds: self.creds_for(session),
            via: self.route_for(session)?.map(Box::new),
        })
    }

    /// Crea el terminal de una sesión según su protocolo.
    fn new_terminal(&self, session: &Session) -> Result<TerminalView, String> {
        let algorithms = Notes::default();
        let backend = self.terminal_backend(session, &algorithms)?;
        let mut view = self.terminal_view(session, backend);
        view.algorithms = algorithms;
        Ok(view)
    }

    /// El terminal de una sesión sobre una conexión: con su fondo, sus
    /// órdenes al conectar y su registro.
    fn terminal_view(&self, session: &Session, backend: TermBackend) -> TerminalView {
        let mut view = TerminalView::new(backend);
        view.set_backdrop(session.backdrop.as_ref());
        // Órdenes al conectar: solo por SSH (en Telnet o serie se
        // escribirían en la pregunta del usuario o de la contraseña).
        if session.protocol == Protocol::Ssh && !session.on_connect.trim().is_empty() {
            view.set_on_connect(on_connect_bytes(session));
        }
        view.log = self.automatic_log(&session.display_name(), &session.target());
        view
    }

    /// Abre la conexión de un terminal según el protocolo de la sesión. En
    /// `algorithms` contará los que usa por SSH.
    fn terminal_backend(
        &self,
        session: &Session,
        algorithms: &Notes,
    ) -> Result<TermBackend, String> {
        let prompter = self.asker().noting(algorithms);
        Ok(match session.protocol {
            Protocol::Telnet => crate::telnet::spawn_session(
                self.rt.handle(),
                session,
                self.route_for(session)?,
                prompter,
                INITIAL_COLS,
                INITIAL_ROWS,
            ),
            Protocol::Serial => crate::serial::spawn(&session.serial, self.waker.clone())
                .map_err(|e| format!("{e:#}"))?,
            _ => crate::ssh::spawn_shell(
                self.rt.handle(),
                self.endpoint_for(session)?,
                prompter,
                INITIAL_COLS,
                INITIAL_ROWS,
            ),
        })
    }

    /// Vuelve a conectar el terminal de una pestaña, conservando su
    /// historial.
    fn restart_terminal(&mut self, index: usize, message: &str) -> Result<(), String> {
        // Una shell o un registro de un contenedor vuelve a abrir lo suyo.
        if let Some(restarted) = self.restart_container_tab(index, message) {
            return restarted;
        }
        let Some(mut session) = self.tabs.get(index).and_then(|t| t.session.clone()) else {
            return Ok(());
        };
        // Con tmux, a la misma sesión, sin preguntar.
        if let Some(TabKind::Terminal(term)) = self.tabs.get(index).map(|t| &t.kind) {
            term.tmux.resume(&mut session);
        }
        self.share_tunnels(index, &mut session);
        let algorithms = Notes::default();
        let backend = self.terminal_backend(&session, &algorithms)?;
        if let Some(TabKind::Terminal(term)) = self.tabs.get_mut(index).map(|t| &mut t.kind) {
            term.restart(backend, message);
            term.algorithms = algorithms;
        }
        Ok(())
    }

    /// El idioma de los ajustes (solo cuesta una comparación). Al cambiarlo,
    /// los títulos de las pestañas que no son de ningún equipo ni de ningún
    /// fichero cambian con él; los que se han puesto a mano, no.
    fn sync_language(&mut self) {
        const TITLES: [&str; 4] = [
            mark!("Terminal local"),
            mark!("Servidor X"),
            mark!("Novedades"),
            mark!("Actualizar GodRemote"),
        ];
        let language = crate::i18n::resolve(self.settings.language);
        if language == crate::i18n::current() {
            return;
        }
        let before = TITLES.map(tr);
        crate::i18n::set(language);
        for tab in &mut self.tabs {
            let title = before.iter().position(|title| *title == tab.title);
            if let Some(title) = title.filter(|_| tab.session.is_none() && !tab.renamed) {
                tab.title = tr(TITLES[title]).into();
            }
        }
    }

    /// Atiende al servidor X integrado: abre su pestaña cuando arranca, la
    /// quita si se para y ajusta su pantalla al espacio de la pestaña.
    fn sync_x_server(&mut self, ctx: &egui::Context) {
        // (Cada aplicación en su ventana, si se quiere y aquí se puede.)
        self.xhost.set_windows(
            self.settings.x_server.windows && xwindows_view::XWindowsView::available(ctx),
        );
        self.xhost.set_initial_size(
            self.content_size.x.round().max(0.0) as u32,
            (self.content_size.y - 30.0).round().max(0.0) as u32,
        );
        if let Some(backend) = self.xhost.take_backend() {
            // Una pantalla anterior ya no sirve.
            self.tabs.retain(|t| !t.x_server);
            let mut view = DesktopView::new(backend, true);
            view.clipboard_on_focus = true;
            self.push_tab(
                tr("Servidor X").into(),
                None,
                TabKind::Desktop(Box::new(view)),
            );
            if let Some(tab) = self.tabs.last_mut() {
                tab.x_server = true;
            }
            self.x_resize = None;
        }
        let Some(server) = self.xhost.running() else {
            // Parado (desde los ajustes): su pestaña ya no muestra nada.
            if let Some(index) = self.tabs.iter().position(|t| t.x_server) {
                self.close_tab(index);
            }
            return;
        };
        // Con las ventanas sueltas, cada una va en su ventana del sistema
        // (esté o no a la vista la pestaña) y la pantalla X es el escritorio.
        if server.rootless().is_some() {
            if let Some(Tab {
                kind: TabKind::Desktop(view),
                ..
            }) = self.tabs.iter_mut().find(|t| t.x_server)
            {
                self.x_windows.show(ctx, &server, view);
            }
            self.x_resize = None;
            return;
        }
        // La pantalla sigue al tamaño de la pestaña cuando deja de cambiar.
        let Some(Tab {
            kind: TabKind::Desktop(view),
            x_server: true,
            ..
        }) = self.tabs.get(self.active)
        else {
            return;
        };
        let wanted = (
            view.last_area.x.round() as u32,
            view.last_area.y.round() as u32,
        );
        if wanted.0 < 64 || wanted.1 < 64 || view.remote_size().is_none_or(|size| size == wanted) {
            self.x_resize = None;
            return;
        }
        match self.x_resize {
            Some((size, since)) if size == wanted => {
                if since.elapsed() >= Duration::from_millis(250) {
                    server.resize(wanted.0, wanted.1);
                    self.x_resize = None;
                } else {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
            }
            _ => {
                self.x_resize = Some((wanted, Instant::now()));
                ctx.request_repaint_after(Duration::from_millis(260));
            }
        }
    }

    /// Inicia un túnel del gestor sobre una conexión SSH propia.
    fn start_tunnel(&mut self, id: Uuid) -> Result<(), String> {
        let saved = self
            .tunnel_store
            .get(id)
            .cloned()
            .ok_or(tr("El túnel ya no existe"))?;
        saved.validate()?;
        let session = saved
            .session
            .and_then(|session| self.tree.resolved_session(session))
            .filter(|session| session.protocol.is_ssh())
            .ok_or(tr("El equipo SSH del túnel ya no existe"))?;
        let endpoint = self.endpoint_for(&session)?;
        let running =
            crate::tunnel_manager::spawn(self.rt.handle(), endpoint, saved.tunnel, self.asker());
        self.tunnel_runs.insert(
            id,
            TunnelRun {
                running,
                retry: None,
            },
        );
        Ok(())
    }

    /// Atiende a los túneles del gestor: su estado, los secretos que haya
    /// que guardar, el arranque automático y la reconexión tras una caída.
    fn poll_tunnels(&mut self, ctx: &egui::Context, secrets: &mut Vec<(String, String)>) {
        // Con el baúl aún sin abrir se pedirían contraseñas guardadas.
        if self.pending_autostart && self.vault_dialog.is_none() {
            self.pending_autostart = false;
            let ids: Vec<Uuid> = self
                .tunnel_store
                .tunnels
                .iter()
                .filter(|t| t.autostart)
                .map(|t| t.id)
                .collect();
            for id in ids {
                if let Err(e) = self.by_itself(|app| app.start_tunnel(id)) {
                    self.notify_tunnel(id, e);
                }
            }
        }
        let now = Instant::now();
        let enabled = self.settings.reconnect;
        let max = self.settings.reconnect_attempts;
        let mut due = vec![];
        for (id, run) in &mut self.tunnel_runs {
            run.running.poll();
            secrets.append(&mut run.running.secrets_to_save);
            match &run.running.state {
                RunState::Connecting(_) => {}
                RunState::Active => run.retry = None,
                RunState::Failed(error) if enabled && worth_retrying(error) => {
                    match &mut run.retry {
                        // Solo se reintenta lo que llegó a funcionar.
                        None if run.running.was_active => {
                            run.retry = Some(Reconnect {
                                attempt: 0,
                                next: Some(now + reconnect_delay(0)),
                            });
                        }
                        None => {}
                        Some(r) => match r.next {
                            Some(at) if now >= at => due.push((*id, r.attempt + 1)),
                            Some(_) => ctx.request_repaint_after(Duration::from_millis(500)),
                            None if r.attempt >= max => {}
                            None => r.next = Some(now + reconnect_delay(r.attempt)),
                        },
                    }
                }
                RunState::Failed(_) | RunState::Stopped => run.retry = None,
            }
        }
        for (id, attempt) in due {
            let started = self.by_itself(|app| app.start_tunnel(id));
            if let Some(run) = self.tunnel_runs.get_mut(&id) {
                run.retry = Some(Reconnect::after(attempt, &started));
            }
            if let Err(e) = started {
                self.notify_tunnel(id, e);
            }
        }
    }

    /// Avisa de que un túnel no ha podido ni empezar.
    fn notify_tunnel(&mut self, id: Uuid, error: String) {
        let name = self
            .tunnel_store
            .get(id)
            .map(|t| t.display_name())
            .unwrap_or_default();
        self.notify(trf!("Túnel «{name}»: {error}", name, error), true);
    }

    /// Estado de cada túnel del gestor, para su ventana.
    fn tunnel_views(&self) -> HashMap<Uuid, TunnelView> {
        let now = Instant::now();
        let max = self.settings.reconnect_attempts;
        self.tunnel_runs
            .iter()
            .map(|(id, run)| {
                let retry = run.retry.as_ref().and_then(|r| match r.next {
                    Some(at) => Some(trf!(
                        "Conexión perdida. Reintento {n} de {max} en {secs} s…",
                        n = r.attempt + 1,
                        max,
                        secs = at.saturating_duration_since(now).as_secs() + 1
                    )),
                    None if matches!(run.running.state, RunState::Connecting(_)) => Some(trf!(
                        "Reconectando… intento {n} de {max}",
                        n = r.attempt,
                        max
                    )),
                    None => None,
                });
                (
                    *id,
                    TunnelView {
                        state: run.running.state.clone(),
                        retry,
                    },
                )
            })
            .collect()
    }

    fn tunnels_window_ui(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.tunnels_window.take() else {
            return;
        };
        let views = self.tunnel_views();
        let browsers = self.open_browsers();
        let (open, requests) =
            window.show(ctx, &mut self.tunnel_store, &self.tree, &views, &browsers);
        for request in requests {
            match request {
                TunnelRequest::Start(id) => {
                    if let Err(e) = self.start_tunnel(id) {
                        self.notify(e, true);
                    }
                }
                TunnelRequest::Stop(id) => self.stop_tunnel(id),
                TunnelRequest::Removed(id) => {
                    self.tunnel_runs.remove(&id);
                }
                TunnelRequest::StopBrowser(id) => self.stop_browser(id),
            }
        }
        if open {
            self.tunnels_window = Some(window);
        } else {
            self.focus_active_terminal();
        }
    }

    /// Marca las pestañas de terminal que han recibido salida (o en las
    /// que ha sonado la campana) mientras no se veían, y los ficheros
    /// seguidos a los que les han llegado líneas nuevas.
    fn note_background_activity(&mut self) {
        let tiles = self.split_tiles();
        let split_visible = tiles.len() >= 2 && tiles.contains(&self.active);
        let notify = self.settings.activity_notice;
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let (output, bell) = match &mut tab.kind {
                TabKind::Terminal(term) => term.take_activity(),
                // (Un fichero seguido no tiene campana.)
                TabKind::Follow(view) => (view.take_activity(), false),
                TabKind::Sftp(view) => (view.take_activity(), false),
                _ => continue,
            };
            let visible = index == self.active
                || (split_visible && tiles.contains(&index))
                || self.detach.is_shown(tab.id);
            if visible || !notify {
                tab.unseen = false;
                tab.rang = false;
            } else {
                tab.unseen |= output;
                tab.rang |= bell;
            }
        }
    }

    /// Pasa a las vistas SFTP el editor de los ajustes y, a las abiertas
    /// desde un terminal, la carpeta en la que está ese terminal.
    fn sync_sftp_views(&mut self) {
        let dirs: Vec<(u64, String, u32)> = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.kind {
                TabKind::Terminal(t) => t.working_dir().map(|dir| (tab.id, dir, t.shell_number())),
                _ => None,
            })
            .collect();
        for tab in &mut self.tabs {
            let TabKind::Sftp(view) = &mut tab.kind else {
                continue;
            };
            if view.editor != self.settings.editor {
                view.editor = self.settings.editor.clone();
            }
            view.max_attempts = self.settings.reconnect_attempts;
            if let Some(source) = tab.follows
                && let Some((_, dir, shell)) = dirs.iter().find(|(id, ..)| *id == source)
            {
                view.terminal_shell = *shell;
                view.follow_dir(dir);
            }
        }
    }

    /// Reconexión automática: los terminales y los exploradores de ficheros
    /// que han perdido la conexión se reintentan con esperas crecientes.
    fn auto_reconnect(&mut self, ctx: &egui::Context) {
        let enabled = self.settings.reconnect;
        let max = self.settings.reconnect_attempts;
        let mut due = vec![];
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let TabKind::Terminal(term) = &tab.kind else {
                continue;
            };
            let line = match &term.state {
                ConnState::Connecting => Line::Connecting,
                ConnState::Connected => Line::Up,
                ConnState::Closed(error) => Line::Lost {
                    error: error.as_deref(),
                    was_up: term.was_connected,
                },
            };
            let enabled = enabled && tab.session.is_some();
            if let Some(attempt) = next_attempt(&mut tab.reconnect, line, enabled, max, ctx) {
                due.push((index, attempt));
            }
        }
        for (index, attempt) in due {
            let tab = self.tabs[index].id;
            // Con una credencial guardada y el baúl bloqueado, se espera a
            // que se desbloquee (o se decida seguir sin él).
            if self.reconnect_waits_for_unlock(tab) {
                continue;
            }
            if let Some(session) = self.tabs[index].session.clone()
                && self.wait_for_unlock(
                    &session,
                    credentials_view::AfterUnlock::Reconnect { tab, attempt },
                )
            {
                continue;
            }
            self.reconnect_tab(index, attempt);
        }
        // Después: el que va por la conexión de un terminal lo espera.
        self.reconnect_explorers(ctx);
    }

    /// Intento `attempt` de reconexión del terminal de una pestaña.
    fn reconnect_tab(&mut self, index: usize, attempt: u32) {
        let max = self.settings.reconnect_attempts;
        let message = trf!("[Reconectando… intento {attempt} de {max}]", attempt, max);
        let started = self.by_itself(|app| app.restart_terminal(index, &message));
        self.tabs[index].reconnect = Some(Reconnect::after(attempt, &started));
        if let Err(e) = started {
            self.notify(e, true);
        }
    }

    /// Pestañas que se pueden reabrir: las de sesiones del árbol y los
    /// terminales locales.
    fn tabs_snapshot(&self) -> SavedTabs {
        self.tabs_snapshot_with_ids().0
    }

    /// Lo mismo, con el identificador de la pestaña abierta de la que sale
    /// cada una (para los espacios de trabajo).
    fn tabs_snapshot_with_ids(&self) -> (SavedTabs, Vec<u64>) {
        let mut active = 0;
        let mut tabs = vec![];
        let mut ids = vec![];
        let front = self.front_tab();
        for tab in &self.tabs {
            let Some(saved) = self.saved_tab(tab) else {
                continue;
            };
            if front == Some(tab.id) {
                active = tabs.len();
            }
            tabs.push(saved);
            ids.push(tab.id);
        }
        (SavedTabs { tabs, active }, ids)
    }

    /// Lo que hace falta para volver a abrir una pestaña, o `None` si no se
    /// puede reabrir: su equipo no está en el árbol (una conexión rápida o
    /// temporal, que no se guarda en ningún sitio), es de un tipo que no
    /// mantiene conexión propia (el editor de un fichero remoto), es una
    /// comparación de dos ficheros (una consulta del momento, con un equipo
    /// por lado), son las novedades de la versión o es la shell de un
    /// contenedor (que sería la del equipo).
    fn saved_tab(&self, tab: &Tab) -> Option<SavedTab> {
        if self.containers.owns_tab(tab.id) {
            return None;
        }
        let session = match &tab.session {
            Some(s) if self.tree.session(s.id).is_some() => Some(s.id),
            Some(_) => return None,
            None => None,
        };
        let ftp = tab.session.as_ref().map(|s| s.protocol) == Some(Protocol::Ftp);
        let kind = match &tab.kind {
            TabKind::Terminal(_) => "terminal",
            TabKind::Sftp(_) if session.is_some() && ftp => "ftp",
            TabKind::Sftp(_) if session.is_some() => "sftp",
            TabKind::Desktop(_) if session.is_some() => "escritorio",
            TabKind::Follow(_) => "seguir",
            _ => return None,
        };
        // Las otras dos carpetas que enseña un explorador.
        let folder = |place| match &tab.kind {
            TabKind::Sftp(view) => view.folder_to_keep(place),
            _ => None,
        };
        Some(SavedTab {
            session,
            kind: kind.to_string(),
            path: match &tab.kind {
                TabKind::Follow(view) => Some(view.path().to_string()),
                TabKind::Sftp(view) => view.folder_to_keep(Place::Right),
                _ => None,
            },
            local_path: folder(Place::Local),
            left_path: folder(Place::Left),
            title: tab.renamed.then(|| tab.title.clone()),
            tmux: match &tab.kind {
                TabKind::Terminal(term) => term.tmux.saved(),
                _ => None,
            },
            left: match &tab.kind {
                TabKind::Sftp(view) => view.left_session(),
                _ => None,
            },
            detached: self.detach.has(tab.id),
            as_root: matches!(&tab.kind, TabKind::Follow(view) if view.is_root()),
        })
    }

    /// Guarda las pestañas abiertas cuando cambian y, al arrancar, reabre
    /// las de la última vez si así se ha pedido.
    fn sync_saved_tabs(&mut self) {
        if let Some(saved) = self.pending_restore.take() {
            // Con el baúl aún sin abrir se pedirían contraseñas guardadas.
            if self.vault_dialog.is_some() {
                self.pending_restore = Some(saved);
                return;
            }
            // (Reabrirlas no es conectarse ahora: no cambia los recientes.)
            self.org.restoring = true;
            self.by_itself(|app| {
                for tab in &saved.tabs {
                    app.reopen_tab(tab);
                }
            });
            self.org.restoring = false;
            if !self.tabs.is_empty() {
                self.active = saved.active.min(self.tabs.len() - 1);
            }
            return;
        }
        let snapshot = self.tabs_snapshot();
        if snapshot != self.saved_tabs {
            if let Ok(data) = serde_json::to_vec_pretty(&snapshot) {
                let _ = crate::paths::write_private(&crate::paths::state_file(), &data);
            }
            self.saved_tabs = snapshot;
        }
    }

    /// Reabre una pestaña guardada, con el nombre que se le hubiera puesto.
    /// Devuelve la pestaña nueva; `None` si no se ha abierto ninguna (su
    /// equipo ya no existe, es de un tipo que esta versión no conoce, o
    /// abrirla ha fallado y ya se ha avisado).
    fn reopen_tab(&mut self, tab: &SavedTab) -> Option<u64> {
        let before = self.tabs.len();
        match (
            tab.session
                .and_then(|id| self.tree.resolved_session(id))
                .map(|mut session| {
                    // Como al conectar: los saltos del perfil de red.
                    crate::net_profile::fill(&mut session);
                    session
                }),
            tab.kind.as_str(),
        ) {
            (None, "terminal") if tab.session.is_none() => self.open_local_terminal(),
            (Some(session), "terminal") => {
                self.open_terminal(crate::tmux::restored(session, tab.tmux.as_ref()))
            }
            (Some(session), "sftp") => self.open_sftp(session, None),
            (Some(session), "ftp") => self.open_ftp(session),
            (Some(session), "escritorio") => self.connect(session, None),
            // Un fichero que se estaba siguiendo: se vuelve a seguir desde
            // su final, como la primera vez. (Sin equipo solo si era de
            // este: si su equipo ya no está en el árbol, no se abre nada.)
            (session, "seguir") if session.is_some() || tab.session.is_none() => {
                match (session, &tab.path) {
                    (Some(session), Some(path)) if tab.as_root => {
                        self.hold_root_follow(session, path.clone())
                    }
                    (session, Some(path)) => self.start_follow(session, path.clone(), None),
                    (_, None) => {}
                }
            }
            _ => {}
        }
        if self.tabs.len() <= before {
            return None;
        }
        let opened = self.tabs.last_mut()?;
        // La pestaña recupera el nombre que se le hubiera puesto.
        if let Some(title) = &tab.title {
            opened.title = title.clone();
            opened.renamed = true;
        }
        let id = opened.id;
        // Y un explorador, sus carpetas y el servidor de su panel izquierdo.
        if let TabKind::Sftp(view) = &mut opened.kind {
            for (place, dir) in [(Place::Right, &tab.path), (Place::Local, &tab.local_path)] {
                if let Some(dir) = dir {
                    view.return_to(place, dir);
                }
            }
        }
        if let Some(left) = tab.left {
            self.open_left_pane(id, left, tab.left_path.as_deref());
        }
        // Y su ventana, si iba suelta.
        if tab.detached {
            self.detach_by_id(id);
        }
        Some(id)
    }

    /// Registro de sesión para un terminal nuevo, si los ajustes piden
    /// registrar siempre.
    fn automatic_log(&self, name: &str, target: &str) -> Option<crate::session_log::SessionLog> {
        if !self.settings.log.always {
            return None;
        }
        match crate::session_log::SessionLog::start(
            &self.settings.log.dir(),
            name,
            target,
            self.settings.log.timestamps,
        ) {
            Ok(log) => Some(log),
            Err(e) => {
                let _ = self.notice_tx.send((
                    trf!(
                        "No se pudo registrar la sesión: {error}",
                        error = format!("{e:#}")
                    ),
                    true,
                ));
                None
            }
        }
    }

    fn open_terminal(&mut self, session: Session) {
        match self.new_terminal(&session) {
            Ok(view) => self.push_tab(
                session.display_name(),
                Some(session),
                TabKind::Terminal(Box::new(view)),
            ),
            Err(e) => self.notify(e, true),
        }
    }

    /// Abre un terminal local con la shell de los ajustes.
    fn open_local_terminal(&mut self) {
        let command = self.settings.local_shell.clone();
        self.open_local_shell(tr("Terminal local"), &command);
    }

    /// Abre un terminal local con la shell indicada (vacía: la habitual).
    fn open_local_shell(&mut self, title: &str, command: &str) {
        match crate::terminal::spawn_local_command(
            command,
            self.waker.clone(),
            INITIAL_COLS,
            INITIAL_ROWS,
        ) {
            Ok(backend) => {
                let mut view = TerminalView::new(backend);
                view.log = self.automatic_log(title, "");
                self.push_tab(title.into(), None, TabKind::Terminal(Box::new(view)))
            }
            Err(e) => self.notify(
                trf!(
                    "No se pudo abrir la shell local «{command}»: {error}",
                    command,
                    error = format!("{e:#}")
                ),
                true,
            ),
        }
    }

    /// Abre SFTP sobre la conexión de un terminal y enlaza la vista con él
    /// para que pueda seguir su carpeta.
    fn open_sftp_for_terminal(&mut self, session: Session, handle: Option<SshHandle>, tab: u64) {
        let before = self.tabs.len();
        let linked = handle.is_some();
        self.open_sftp(session, handle);
        if linked
            && self.tabs.len() > before
            && let Some(new) = self.tabs.last_mut()
        {
            new.follows = Some(tab);
            if let TabKind::Sftp(view) = &mut new.kind {
                view.linked = true;
            }
        }
    }

    fn open_sftp(&mut self, session: Session, shared: Option<SshHandle>) {
        // (Un equipo FTP se abre en el mismo explorador, sin SSH.)
        if shared.is_none() && session.protocol == Protocol::Ftp {
            return self.open_ftp(session);
        }
        let source = match shared {
            Some(handle) => SftpSource::Existing(handle),
            None => match self.endpoint_for(&session) {
                Ok(endpoint) => SftpSource::Connect(Box::new(endpoint)),
                Err(e) => return self.notify(e, true),
            },
        };
        let client = crate::sftp::spawn(self.rt.handle(), source, self.asker());
        self.push_tab(
            format!("{} (SFTP)", session.display_name()),
            Some(session),
            TabKind::Sftp(Box::new(SftpView::new(client))),
        );
    }

    /// Tamaño (en píxeles) que se pedirá para un escritorio RDP integrado.
    #[cfg(feature = "rdp-integrado")]
    fn desktop_size(&self, session: &Session) -> (u16, u16) {
        if session.rdp.fit_window {
            // El alto descuenta la barra de la pestaña.
            let w = self.content_size.x.clamp(640.0, 7680.0);
            let h = (self.content_size.y - 34.0).clamp(480.0, 4320.0);
            (w as u16, h as u16)
        } else {
            (
                session.rdp.width.clamp(640, 7680) as u16,
                session.rdp.height.clamp(480, 4320) as u16,
            )
        }
    }

    /// Crea la vista de un escritorio remoto integrado (RDP o VNC).
    fn new_desktop(&self, session: &Session) -> Result<DesktopView, String> {
        let password = self.creds_for(session).password;
        let via = self.route_for(session)?;
        let algorithms = Notes::default();
        let prompter = self.asker().noting(&algorithms);
        let backend: DesktopBackend = match session.protocol {
            Protocol::Vnc => {
                crate::vnc::spawn_via(self.rt.handle(), session.clone(), password, via, prompter)
            }
            #[cfg(feature = "rdp-integrado")]
            _ => crate::rdp_client::spawn_via(
                self.rt.handle(),
                crate::rdp::keyboard::with_settings(session, &self.settings.rdp_keyboard),
                password,
                self.desktop_size(session),
                via,
                prompter,
            ),
            #[cfg(not(feature = "rdp-integrado"))]
            _ => {
                let _ = (password, via, prompter);
                return Err(tr("Esta edición no incluye el cliente RDP integrado").into());
            }
        };
        let clipboard = session.protocol == Protocol::Vnc || session.rdp.clipboard;
        let mut view = DesktopView::new(backend, clipboard);
        view.algorithms = algorithms;
        // El escritorio RDP sigue al tamaño de la pestaña, si así se quiere.
        view.follow_size = session.protocol == Protocol::Rdp && session.rdp.follows_tab_size();
        view.set_ctrl_alt_end(session.protocol == Protocol::Rdp);
        Ok(view)
    }

    fn open_desktop(&mut self, session: Session) {
        match self.new_desktop(&session) {
            Ok(view) => self.push_tab(
                session.display_name(),
                Some(session),
                TabKind::Desktop(Box::new(view)),
            ),
            Err(e) => self.notify(e, true),
        }
    }

    fn open_rdp(&mut self, session: Session) {
        if !session.jumps.is_empty() {
            return self.notify(
                tr("Los saltos solo funcionan con el cliente RDP integrado: \
                     ábrelo integrado o quita los saltos de la sesión"),
                true,
            );
        }
        // (mstsc no admite que se le dé la contraseña: ahí no se consulta.)
        if (session.keepass.is_some() || session.bitwarden.is_some()) && !cfg!(windows) {
            return self.open_rdp_keepass(session);
        }
        let known = self.creds_for(&session).password;
        if known.is_some() || cfg!(windows) {
            // En Windows, mstsc gestiona él mismo las credenciales.
            self.launch_rdp(&session, known.as_deref());
        } else {
            self.rdp_prompt = Some(RdpPrompt {
                password: String::new(),
                save: self.vault.is_some() && session.can_save_secrets(),
                session,
                focused: false,
            });
        }
    }

    fn launch_rdp(&mut self, session: &Session, password: Option<&str>) {
        match crate::rdp::launch(session, password) {
            Ok((mut child, log)) => {
                self.connect_all.launched(session.id, None);
                self.notify(
                    trf!(
                        "Cliente RDP lanzado para {name}",
                        name = session.display_name()
                    ),
                    false,
                );
                let name = session.display_name();
                let temporary = session.temporary.then_some(session.id);
                let tx = self.notice_tx.clone();
                let waker = self.waker.clone();
                std::thread::spawn(move || {
                    let status = child.wait();
                    let failed = !status.as_ref().is_ok_and(|s| s.success());
                    let msg = if failed {
                        let detail = log
                            .and_then(|p| std::fs::read_to_string(p).ok())
                            .map(|text| rdp_error_summary(&text))
                            .unwrap_or_default();
                        trf!("RDP «{name}» terminó con error. {detail}", name, detail)
                    } else {
                        trf!("Sesión RDP «{name}» finalizada", name)
                    };
                    if let Some(id) = temporary {
                        crate::rdp::remove_files(id);
                    }
                    let _ = tx.send((msg, failed));
                    waker();
                });
            }
            Err(e) => {
                self.connect_all
                    .launched(session.id, Some(format!("{e:#}")));
                self.notify(format!("{e:#}"), true)
            }
        }
    }

    /// Vuelve a leer la configuración del disco (tras restaurar una copia
    /// de seguridad). El baúl queda bloqueado: puede ser otro.
    fn reload_config(&mut self, ctx: &egui::Context) {
        // (Si no se entiende, siguen los que había.)
        if let Ok(tree) = damaged::read(&crate::paths::sessions_file(), Tree::load) {
            self.tree = tree;
        }
        self.themes = ThemeStore::load(&crate::paths::themes_dir());
        self.settings = load_settings();
        self.settings.fix_themes(|name| self.themes.exists(name));
        // Puede ser otro tema, o el mismo nombre con otros colores.
        self.applied_theme = None;
        self.sync_theme(ctx);
        crate::highlight::set(&self.settings.highlight);
        crate::terminal::set_link_click(self.settings.link_click);
        crate::terminal::set_paste_guard(self.settings.confirm_paste);
        crate::terminal::set_integration(&self.settings.term_integration);
        crate::terminal::set_images(self.settings.term_images);
        self.xhost.configure(
            self.settings.x_server.embedded,
            self.settings.x_server.listen_local,
        );
        self.macros = damaged::open(&crate::paths::macros_file(), MacroStore::load);
        // Los túneles en marcha eran de la configuración anterior.
        self.tunnel_runs.clear();
        self.tunnel_store = damaged::open(&crate::paths::tunnels_file(), TunnelStore::read);
        self.tunnels_window = None;
        self.dashboard_window = None;
        self.org.reload_views();
        self.workspaces_reload();
        self.vault = None;
        self.selected = None;
        self.editor = None;
        self.folder_editor = None;
        self.themes_window = None;
        self.macros_window = None;
        if Vault::exists(&crate::paths::vault_file()) {
            self.vault_dialog = Some(VaultDialog::Unlock {
                password: String::new(),
                error: None,
                focus: true,
            });
        }
    }

    /// `true` si las sesiones RDP pueden abrirse con el cliente integrado:
    /// la edición lo incluye y los ajustes no lo desactivan.
    fn embedded_rdp_enabled(&self) -> bool {
        crate::HAS_EMBEDDED_RDP && self.settings.rdp_embedded
    }

    /// Abre una sesión con el protocolo indicado (o el suyo propio).
    fn connect(&mut self, session: Session, protocol: Option<Protocol>) {
        // Con una credencial guardada y el baúl bloqueado, primero el baúl.
        let then = credentials_view::AfterUnlock::Connect(Box::new(session.clone()), protocol);
        if self.wait_for_unlock(&session, then) {
            return;
        }
        self.connect_now(session, protocol);
    }

    /// Abre la sesión ya, con el baúl como esté (sin él, se pregunta).
    fn connect_now(&mut self, mut session: Session, protocol: Option<Protocol>) {
        crate::credentials::fill_username(&mut session, self.vault.as_ref());
        // Lo que el perfil de red pone por defecto, si su ficha y su
        // carpeta no lo dicen (véase `crate::net_profile`).
        crate::net_profile::fill(&mut session);
        self.tree.note_if_saved(&mut session);
        self.note_recent(&session);
        match protocol.unwrap_or(session.protocol) {
            Protocol::Ssh | Protocol::Telnet | Protocol::Serial => self.open_terminal(session),
            Protocol::Sftp => self.open_sftp(session, None),
            Protocol::Rdp if session.rdp.embedded && self.embedded_rdp_enabled() => {
                self.open_desktop(session)
            }
            Protocol::Rdp => self.open_rdp(session),
            Protocol::Vnc => self.open_desktop(session),
            Protocol::Ftp => self.open_ftp(session),
        }
    }

    fn apply_tree_actions(&mut self, ctx: &egui::Context, actions: Vec<TreeAction>) {
        for action in actions {
            // Las carpetas compartidas son de solo lectura.
            let Some(action) = self.share_guard(action) else {
                continue;
            };
            match action {
                TreeAction::Select(id) => self.selected = Some(id),
                TreeAction::Connect(id) => {
                    if let Some(s) = self.tree.resolved_session(id) {
                        self.connect(s, None);
                    }
                }
                TreeAction::OpenAs(id, protocol) => {
                    if let Some(s) = self.tree.resolved_session(id) {
                        self.connect(s, Some(protocol));
                    }
                }
                TreeAction::OpenRdp(id, embedded) => {
                    if embedded && !self.embedded_rdp_enabled() {
                        self.notify(
                            if crate::HAS_EMBEDDED_RDP {
                                tr("El cliente RDP integrado está desactivado en Ajustes")
                            } else {
                                tr("Esta edición no incluye el cliente RDP integrado")
                            },
                            true,
                        );
                    } else if let Some(mut s) = self.tree.resolved_session(id) {
                        s.rdp.embedded = embedded;
                        self.connect(s, None);
                    }
                }
                TreeAction::Edit(id) => {
                    if let Some(s) = self.tree.session(id).cloned() {
                        let parent = self.tree.parent_of(id);
                        self.editor = Some(SessionEditor::edit(s, parent));
                    }
                }
                TreeAction::Duplicate(id) => {
                    if let Some(original) = self.tree.session(id).cloned() {
                        let mut copy = original.clone();
                        copy.id = Uuid::new_v4();
                        copy.name = trf!("{name} (copia)", name = original.display_name());
                        // (Las etiquetas se copian; ser favorito, no.)
                        copy.favorite = false;
                        if let Some(vault) = &mut self.vault {
                            for (from, to) in [
                                (original.password_key(), copy.password_key()),
                                (original.passphrase_key(), copy.passphrase_key()),
                                (original.totp_key(), copy.totp_key()),
                            ] {
                                if let Some(secret) = vault.get(&from).map(str::to_string) {
                                    let _ = vault.set(&to, &secret);
                                }
                            }
                        }
                        let parent = self.tree.parent_of(id);
                        self.tree.upsert_session(parent, copy);
                        self.save_tree();
                    }
                }
                TreeAction::Delete(id) => self.confirm_delete = Some(id),
                TreeAction::NewSession(parent) => self.editor = Some(self.new_session(parent)),
                TreeAction::NewFromList(parent) => {
                    self.hosts_bulk = Some(hosts_bulk::BulkHosts::new(parent));
                }
                TreeAction::CopyAsSsh(id) => self.copy_as_ssh(ctx, id),
                TreeAction::NewFolder(parent) => {
                    self.folder_editor = Some(FolderEditor::new(parent));
                }
                TreeAction::RenameFolder(id) => {
                    if let Some(Node::Folder(f)) = self.tree.find(id) {
                        self.folder_editor = Some(FolderEditor::edit(f, self.tree.parent_of(id)));
                    }
                }
                TreeAction::RunOnFolder(id) => {
                    self.fleet_window = Some(FleetWindow::new(Some(id)));
                }
                TreeAction::ConnectAll(id) => {
                    self.open_connect_all(crate::connect_all::Source::Folder(id));
                }
                TreeAction::Dashboard(id) => self.open_dashboard(Some(id)),
                TreeAction::Containers(id) => self.open_containers(id),
                TreeAction::Diagnose(id) => self.diagnose_tree_session(id),
                TreeAction::WakeOnLan(id) => self.wake_on_lan(id),
                TreeAction::Notes(id) => self.open_notes(id),
                TreeAction::Browser(id) => self.open_browser_for_session(id),
                TreeAction::Move(id, parent) => {
                    if self.tree.move_node(id, parent) {
                        self.save_tree();
                    } else {
                        self.notify(tr("No se puede mover una carpeta dentro de sí misma"), true);
                    }
                }
                TreeAction::Organizer(action) => self.organizer_action(action),
                TreeAction::Inventory(action) => self.inventory_action(action),
                TreeAction::Look(action) => self.tree_look_action(action),
            }
        }
    }

    /// Carpeta donde crear cosas nuevas según la selección actual.
    fn target_folder(&self) -> Option<Uuid> {
        let id = self.selected?;
        match self.tree.find(id)? {
            Node::Folder(f) => Some(f.id),
            Node::Session(_) => self.tree.parent_of(id),
        }
        // (En una carpeta compartida o de inventario no se crea nada.)
        .filter(|folder| {
            !crate::share::is_shared(*folder) && !crate::inventory::is_closed(&self.tree, *folder)
        })
    }

    // ------------------------------------------------------------------
    // Paneles
    // ------------------------------------------------------------------

    /// La barra de herramientas. `fit`: cómo cabe en el ancho que hay (con o
    /// sin el nombre de la aplicación, en una fila o en varias; véase
    /// `titlebar`).
    fn toolbar(&mut self, ui: &mut egui::Ui, fit: titlebar::Fit) {
        titlebar::row(ui, fit, |ui| {
            if fit.title {
                ui.label(RichText::new("GodRemote").strong().size(16.0));
                ui.separator();
            }
            // Los botones y menús, en el orden y con los grupos elegidos en
            // ⚙ Ajustes → Menú (véase `menu_bar`).
            self.menu_bar(ui);
        });
    }

    fn macros_menu(&mut self, ui: &mut egui::Ui) {
        let can_run = self.active_terminal().is_some();
        let recording = self.active_terminal().is_some_and(|t| t.is_recording());
        let mut run = None;
        let mut toggle_recording = false;
        let mut manage = false;
        let mut create = false;
        ui.menu_button(tr("⚡ Snippets"), |ui| {
            ui.set_min_width(260.0);
            if self.macros.macros.is_empty() {
                ui.weak(tr("Aún no hay snippets"));
            }
            for m in &self.macros.macros {
                let mut button = egui::Button::new(format!("▶ {}", crate::mask::names(&m.name)));
                if let Some(shortcut) = &m.shortcut {
                    button = button.shortcut_text(shortcut.to_string());
                }
                if ui
                    .add_enabled(can_run, button)
                    .on_disabled_hover_text(tr("Abre un terminal conectado"))
                    .clicked()
                {
                    run = Some(m.id);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(tr("➕ Nuevo snippet…")).clicked() {
                create = true;
                ui.close();
            }
            let label = if recording {
                tr("⏹ Detener y guardar…")
            } else {
                tr("⏺ Grabar tecleando en el terminal activo")
            };
            if ui
                .add_enabled(can_run, egui::Button::new(label))
                .on_disabled_hover_text(tr("Abre un terminal conectado"))
                .clicked()
            {
                toggle_recording = true;
                ui.close();
            }
            if ui.button(tr("Gestionar snippets y atajos…")).clicked() {
                manage = true;
                ui.close();
            }
        })
        .response
        .on_hover_text(tr(
            "Textos y órdenes que se envían al terminal desde aquí o con un atajo",
        ));
        if let Some(id) = run {
            self.run_macro(id);
        }
        if toggle_recording {
            let mut finished = None;
            if let Some(term) = self.active_terminal() {
                if term.is_recording() {
                    finished = Some(term.stop_recording());
                } else {
                    term.start_recording();
                    term.request_focus();
                }
            }
            if let Some(bytes) = finished {
                self.finish_recording(bytes);
            }
        }
        if manage {
            self.macros_window = Some(MacrosWindow::new(&self.macros, None));
        }
        if create {
            self.macros_window = Some(MacrosWindow::new_snippet());
        }
    }

    fn recorded_macro_ui(&mut self, ctx: &egui::Context) {
        let Some(recorded) = &mut self.recorded_macro else {
            return;
        };
        let mut save = false;
        let mut close = false;
        egui::Modal::new(egui::Id::unique("recorded_macro")).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(420.0);
            ui.heading(tr("Guardar snippet"));
            ui.label(tr("Nombre de lo que acabas de grabar:"));
            let resp =
                ui.add(egui::TextEdit::singleline(&mut recorded.name).desired_width(f32::INFINITY));
            if !recorded.focused {
                resp.request_focus();
                recorded.focused = true;
            }
            ui.add(
                egui::Label::new(
                    RichText::new(crate::macros::encode(&recorded.bytes))
                        .monospace()
                        .weak(),
                )
                .truncate(),
            );
            let enter = modal::pressed(ui, egui::Key::Enter);
            let valid = !recorded.name.trim().is_empty();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(valid, egui::Button::new(tr("Guardar")))
                    .clicked()
                    || (enter && valid)
                {
                    save = true;
                }
                if ui.button(tr("Descartar")).clicked() || modal::pressed(ui, egui::Key::Escape) {
                    close = true;
                }
            });
        });
        if save {
            if let Some(recorded) = self.recorded_macro.take() {
                let id = self
                    .macros
                    .add(&recorded.name, crate::macros::encode(&recorded.bytes));
                match self.macros.save(&crate::paths::macros_file()) {
                    // Se abre la ventana de snippets con el nuevo, por si se
                    // le quiere retocar o asignar un atajo.
                    Ok(()) => {
                        self.macros_window = Some(MacrosWindow::new(&self.macros, Some(id)));
                    }
                    Err(e) => self.notify(
                        trf!(
                            "No se pudo guardar el snippet: {error}",
                            error = format!("{e:#}")
                        ),
                        true,
                    ),
                }
            }
        } else if close {
            self.recorded_macro = None;
            self.focus_active_terminal();
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Lo primero de todo (en el extremo derecho), el aviso del modo
            // presentación: no debe pasar desapercibido.
            self.presentation_status(ui);
            // Después el estado del baúl (derecha); el túnel y los avisos
            // ocupan el resto (véase `status_bar`).
            match &self.vault {
                Some(v) => ui.colored_label(
                    ok_color(),
                    trf!("🔓 Baúl abierto · {n} secreto(s)", n = v.len()),
                ),
                None => ui.colored_label(warn_color(), tr("🔒 Baúl bloqueado")),
            };
            self.update_notice(ui);
            self.crash_notice(ui);
            self.sync_status(ui);
            self.dashboard_status(ui);
            self.net_profile_status(ui);
            self.activity_status(ui);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                self.status_left(ui);
            });
        });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        self.organizer_top(ui);
        ui.add_space(4.0);
        let mut actions = vec![];
        let folders = self.tree.folder_paths();
        // Colores y marcas de cada nodo, para todas las filas.
        tree_look_view::publish(ui.ctx(), &self.tree, self.settings.tree_marks);
        egui::ScrollArea::vertical()
            .id_salt("tree_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.filter.trim().is_empty() {
                    // Favoritos, recientes y vistas guardadas.
                    let (org, tree) = (&mut self.org, &self.tree);
                    tags_view::sections(ui, org, tree, self.selected, &folders, &mut actions);
                }
                // (Con la búsqueda activa no se arrastra.)
                let mut dnd =
                    tree_look_view::Dnd::new(self.filter.trim().is_empty(), &mut self.main_window);
                if self.tree.nodes.is_empty() {
                    ui.add_space(12.0);
                    if damaged::is_unread(&crate::paths::sessions_file()) {
                        // Los hay, pero no se ven.
                        ui.colored_label(
                            warn_color(),
                            tr("⚠ No se ha podido leer sessions.json, el fichero de tus equipos."),
                        );
                        ui.weak(tr(
                            "No se ha tocado. Puedes restaurar una copia de seguridad (en los \
                             ajustes, «Importar y copias de seguridad»); si guardas algo antes, \
                             se aparta con otro nombre.",
                        ));
                    } else {
                        ui.weak(tr("Aún no hay equipos."));
                        ui.weak(tr("Crea una sesión con «➕ Sesión»."));
                    }
                } else if self.filter.trim().is_empty() {
                    tree_ui(
                        ui,
                        &self.tree.nodes,
                        self.selected,
                        &folders,
                        &mut actions,
                        &mut dnd,
                    );
                } else {
                    // Palabras y `#etiquetas`: todas deben cumplirse.
                    let put = self.net_filter.as_ref();
                    let scope = net_profile_view::filter_scope(&self.filter, put);
                    let found = tree_look_view::searched_in(ui.ctx(), &self.filter, scope);
                    let found = found.unwrap_or_default();
                    if found.is_empty() {
                        tags_view::no_results(ui, &self.filter);
                    }
                    for s in found.sessions(&self.tree) {
                        found_row(ui, s, self.selected, &folders, &mut actions, &found);
                    }
                }
                // Clic derecho en el hueco libre: crear en la raíz. (Siempre
                // queda un poco, para soltar ahí lo que se arrastra.)
                let free = ui.available_size().max(egui::vec2(0.0, 24.0));
                let rest = ui.allocate_response(free, egui::Sense::click());
                dnd.finish(ui, &self.tree, rest.rect, &mut actions);
                rest.context_menu(|ui| {
                    if ui.button(tr("➕ Nueva sesión")).clicked() {
                        actions.push(TreeAction::NewSession(None));
                        ui.close();
                    }
                    hosts_bulk::menu_entry(ui, None, &mut actions);
                    if ui.button(tr("📁 Nueva carpeta")).clicked() {
                        actions.push(TreeAction::NewFolder(None));
                        ui.close();
                    }
                    inventory_view::new_entry(ui, None, &mut actions);
                    tags_view::new_view_entry(ui, &mut actions);
                });
            });
        let ctx = ui.ctx().clone();
        self.apply_tree_actions(&ctx, actions);
    }

    /// Pestañas (por índice) que forman el mosaico de la vista dividida.
    fn split_tiles(&self) -> Vec<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| {
                matches!(tab.kind, TabKind::Terminal(_))
                    && self.split.includes(tab.id)
                    && !self.detach.has(tab.id)
            })
            .map(|(index, _)| index)
            .take(MAX_TILES)
            .collect()
    }

    /// Botón de la barra de pestañas que abre las opciones de la vista
    /// dividida.
    fn split_button(&mut self, ui: &mut egui::Ui) {
        use egui::containers::menu::{MenuButton, MenuConfig};
        let terminals: Vec<(u64, String)> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| matches!(tab.kind, TabKind::Terminal(_)) && !self.detach.has(tab.id))
            .map(|(i, tab)| {
                let title = crate::mask::names(&tab.title);
                (tab.id, format!("{}. {title}", i + 1))
            })
            .collect();
        let label = if self.split.enabled {
            RichText::new(tr("⊞ Dividida")).strong()
        } else {
            RichText::new(tr("⊞ Dividir"))
        };
        let config =
            MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let was_enabled = self.split.enabled;
        let split = &mut self.split;
        let (response, _) = MenuButton::new(label).config(config).ui(ui, |ui| {
            ui.set_min_width(280.0);
            ui.set_max_width(340.0);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.checkbox(&mut split.enabled, tr("Ver varios terminales a la vez"));
            ui.weak(tr(
                "Los terminales se reparten en mosaico. Un clic en uno le da el teclado; \
                 doble clic en su título lo deja a pantalla completa.",
            ));
            ui.add_enabled_ui(split.enabled, |ui| {
                ui.radio_value(&mut split.all, true, tr("Todos los terminales abiertos"));
                ui.radio_value(&mut split.all, false, tr("Solo los que elija:"));
                ui.add_enabled_ui(!split.all, |ui| {
                    ui.indent("split_tabs", |ui| {
                        for (id, title) in &terminals {
                            let mut on = split.chosen.contains(id);
                            if ui.checkbox(&mut on, title).changed() {
                                if on {
                                    split.chosen.insert(*id);
                                } else {
                                    split.chosen.remove(id);
                                }
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Columnas"));
                    ui.selectable_value(&mut split.columns, 0, tr("Auto"));
                    for n in 1..=4 {
                        ui.selectable_value(&mut split.columns, n, n.to_string());
                    }
                });
            });
        });
        response.on_hover_text(tr("Ver varios terminales a la vez, en mosaico"));
        if self.split.enabled != was_enabled {
            self.focus_active_terminal();
        }
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let mut close = None;
        ui.horizontal(|ui| {
            self.split_button(ui);
            // En el mosaico los terminales no llevan su cabecera completa:
            // la difusión se maneja desde aquí.
            let tiles = self.split_tiles();
            if tiles.len() >= 2 && tiles.contains(&self.active) {
                let terminals: Vec<(u64, String, bool)> = self
                    .tabs
                    .iter()
                    .enumerate()
                    .filter_map(|(i, tab)| match &tab.kind {
                        TabKind::Terminal(t) => Some((
                            tab.id,
                            format!("{}. {}", i + 1, crate::mask::names(&tab.title)),
                            t.is_connected(),
                        )),
                        _ => None,
                    })
                    .collect();
                let current = self.tabs[self.active].id;
                broadcast_button(ui, &mut self.broadcast, &terminals, current);
            }
            ui.separator();
            self.tab_strip(ui, &mut close);
        });
        if let Some(i) = close {
            self.request_close(&[i]);
        }
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui, close: &mut Option<usize>) {
        let mut activate = None;
        let mut action = None;
        // Fin de la edición de un título: guardar (true) o descartar.
        let mut rename_end = None;
        // Posición de cada pestaña en pantalla, para reordenar arrastrando.
        let mut rects: Vec<egui::Rect> = Vec::with_capacity(self.tabs.len());
        // Todas, para el botón que las enseña en una lista.
        let entries: Vec<tab_strip::Entry> = self
            .tabs
            .iter()
            .map(|tab| {
                let (icon, status) = tab_badge(tab, ui.visuals());
                let mark = tab.mark();
                let title = crate::mask::names(&tab.title).into_owned();
                tab_strip::Entry {
                    title,
                    icon,
                    status,
                    mark,
                    elsewhere: self.detach.has(tab.id),
                }
            })
            .collect();
        let active = self.tabs.get(self.active).map(|tab| tab_strip::Active {
            index: self.active,
            id: tab.id,
        });
        // Con muchas pestañas, la fila se desplaza (véase `tab_strip`).
        let strip = tab_strip::Strip::new(&entries, active)
            .dragging(self.tab_drag.is_some())
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, tab) in self.tabs.iter().enumerate() {
                        // Las sueltas van en su ventana: aquí no ocupan sitio.
                        if self.detach.has(tab.id) {
                            rects
                                .push(egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::ZERO));
                            continue;
                        }
                        let why_not = detach::why_not(tab, self.detach.available());
                        let (icon, color) = tab_badge(tab, ui.visuals());
                        let scope = ui.scope(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            status_dot(ui, color);
                            // Título en edición: un campo de texto en su sitio.
                            if let Some((id, text, focused)) = &mut self.tab_rename
                                && *id == tab.id
                            {
                                let mut field = egui::TextEdit::singleline(text)
                                    .hint_text(crate::mask::names(&tab.title).into_owned())
                                    .desired_width(150.0)
                                    .show(ui);
                                if !*focused {
                                    // Con todo el nombre seleccionado:
                                    // escribir lo sustituye.
                                    field.response.request_focus();
                                    let end = egui::text::CCursor::new(text.chars().count());
                                    field.state.cursor.set_char_range(Some(
                                        egui::text::CCursorRange::two(
                                            egui::text::CCursor::new(0),
                                            end,
                                        ),
                                    ));
                                    field.state.store(ui.ctx(), field.response.id);
                                    *focused = true;
                                } else if field.response.lost_focus() {
                                    let (escape, enter, tab, pointer) = ui.input(|i| {
                                        (
                                            i.key_pressed(egui::Key::Escape),
                                            i.key_pressed(egui::Key::Enter),
                                            i.key_pressed(egui::Key::Tab),
                                            i.pointer.any_pressed()
                                                || i.pointer.any_released()
                                                || i.pointer.any_down(),
                                        )
                                    });
                                    // La tecla que cierra la edición es del
                                    // campo: no debe llegar al terminal.
                                    ui.input_mut(|i| {
                                        i.events.retain(|event| {
                                            !matches!(
                                                event,
                                                egui::Event::Key {
                                                    key: egui::Key::Enter | egui::Key::Escape,
                                                    pressed: true,
                                                    ..
                                                }
                                            )
                                        })
                                    });
                                    if escape {
                                        // Escape lo deja como estaba.
                                        rename_end = Some(false);
                                    } else if enter || tab || pointer {
                                        // Intro o un clic fuera lo guardan.
                                        rename_end = Some(true);
                                    } else {
                                        // Otro control ha tomado el foco sin
                                        // que el usuario hiciera nada: se
                                        // sigue editando.
                                        field.response.request_focus();
                                    }
                                }
                                return;
                            }
                            let in_group = matches!(tab.kind, TabKind::Terminal(_))
                                && self.broadcast.includes(tab.id);
                            let bell = tab.mark();
                            // (Con el modo presentación, el nombre del
                            // equipo sale tapado: véase `crate::mask`.)
                            let shown = crate::mask::names(&tab.title);
                            let mut label = RichText::new(format!("{bell}{icon} {shown}"));
                            if in_group {
                                label = label.color(warn_color());
                            } else if tab.unseen || tab.rang || tab.alert.is_some() {
                                // Actividad sin ver: destacado.
                                label = label.strong().color(ui.visuals().hyperlink_color);
                            }
                            let resp = ui
                                .selectable_label(self.active == i, label)
                                .interact(egui::Sense::click_and_drag());
                            // (Un explorador con dos servidores dice cuáles;
                            // un fichero seguido o una comparación, de qué
                            // ficheros son.)
                            let sftp_hint = match &tab.kind {
                                TabKind::Sftp(view) => view.tab_hint(),
                                TabKind::Follow(view) => Some(view.tab_hint()),
                                TabKind::Diff(view) => Some(view.tab_hint()),
                                TabKind::Editor(view) => view.root_hint(),
                                _ => None,
                            };
                            let sftp_hint =
                                sftp_hint.map(|hint| crate::mask::names(&hint).into_owned());
                            let alert = tab
                                .alert
                                .as_ref()
                                .map(|alert| crate::mask::names(&alert.text).into_owned());
                            let hover = if in_group {
                                tr("Recibe lo que se escriba con la difusión activa")
                            } else if let Some(alert) = &alert {
                                alert.as_str()
                            } else if tab.rang {
                                tr("Ha sonado la campana en este terminal")
                            } else if tab.unseen {
                                tr("Hay salida nueva sin ver")
                            } else if let Some(hint) = &sftp_hint {
                                hint.as_str()
                            } else if tab.is_temporary() {
                                temp_connect::tab_hover()
                            } else {
                                tr("Arrastra para cambiarla de sitio; doble clic para renombrarla")
                            };
                            let resp = resp.on_hover_text(hover);
                            if resp.double_clicked() {
                                action = Some(TabAction::Rename(i));
                            } else if resp.clicked() {
                                activate = Some(i);
                            }
                            if resp.drag_started() {
                                self.tab_drag = Some(tab.id);
                            }
                            let mut detach_chosen = false;
                            let mut console_chosen = false;
                            resp.context_menu(|ui| {
                                // (Sin contar las sueltas, que no están en la
                                // barra.)
                                let own = |j: &usize| !self.detach.has(self.tabs[*j].id);
                                let before = (0..i).any(|j| own(&j));
                                let after = (i + 1..self.tabs.len()).any(|j| own(&j));
                                let mut item = |ui: &mut egui::Ui, text: &str, a: TabAction| {
                                    if ui.button(text).clicked() {
                                        action = Some(a);
                                        ui.close();
                                    }
                                };
                                item(ui, tr("✏ Renombrar…"), TabAction::Rename(i));
                                if tab_strip::offers_duplicate(tab) {
                                    item(ui, tr("Duplicar"), TabAction::Duplicate(i));
                                }
                                if tab_strip::offers_console(tab) {
                                    console_chosen = crate::terminal::another::menu_entry(ui);
                                }
                                if tab_strip::offers_stop_follow(tab) {
                                    item(ui, tr("Dejar de seguir"), TabAction::StopFollow(i));
                                }
                                if tab_strip::offers_reconnect(tab) {
                                    item(ui, tr("🔄 Reconectar"), TabAction::Reconnect(i));
                                }
                                if tab_strip::offers_sftp(tab) {
                                    item(ui, tr("📂 Abrir SFTP"), TabAction::OpenSftp(i));
                                }
                                if tab_strip::offers_browser(tab) {
                                    item(ui, tr("🌐 Navegador"), TabAction::Browser(i));
                                }
                                detach_chosen = detach::menu_entry(ui, why_not);
                                ui.separator();
                                ui.add_enabled_ui(before, |ui| {
                                    item(ui, tr("Mover al principio"), TabAction::MoveFirst(i));
                                });
                                ui.add_enabled_ui(after, |ui| {
                                    item(ui, tr("Mover al final"), TabAction::MoveLast(i));
                                });
                                ui.separator();
                                item(ui, tr("Cerrar"), TabAction::Close(i));
                                ui.add_enabled_ui(before || after, |ui| {
                                    item(ui, tr("Cerrar las demás"), TabAction::CloseOthers(i));
                                });
                                ui.add_enabled_ui(after, |ui| {
                                    item(
                                        ui,
                                        tr("Cerrar las de la derecha"),
                                        TabAction::CloseRight(i),
                                    );
                                });
                            });
                            if detach_chosen {
                                action = Some(TabAction::Detach(i));
                            }
                            if console_chosen {
                                action = Some(TabAction::Console(i));
                            }
                            if resp.middle_clicked()
                                || chrome::close_button(ui)
                                    .on_hover_text(tr("Cerrar pestaña"))
                                    .clicked()
                            {
                                *close = Some(i);
                            }
                        });
                        rects.push(scope.response.rect);
                        // Color de la carpeta o del equipo, bajo la pestaña.
                        if let Some(color) = tab.session.as_ref().and_then(|s| s.color) {
                            let r = scope.response.rect;
                            ui.painter().rect_filled(
                                egui::Rect::from_min_max(
                                    egui::pos2(r.left(), r.bottom() - 1.0),
                                    egui::pos2(r.right(), r.bottom() + 2.0),
                                ),
                                1.0,
                                chrome::visible_on(color.color32(), ui.visuals().panel_fill),
                            );
                        }
                        ui.separator();
                    }
                });
                rects.clone()
            });
        if let Some(i) = strip.pick {
            // (Si va suelta, se trae al frente su ventana.)
            self.show_tab(i);
        }
        if let Some(i) = activate {
            self.active = i;
            self.focus_active_terminal();
        }
        if let Some(keep) = rename_end {
            self.finish_tab_rename(keep);
        }
        self.drag_tab(ui, &rects);
        if let Some(action) = action {
            self.apply_tab_action(action);
        }
    }

    /// Termina la edición del título de una pestaña, guardándolo o no.
    fn finish_tab_rename(&mut self, keep: bool) {
        let Some((id, text, _)) = self.tab_rename.take() else {
            return;
        };
        let title = text.trim();
        if keep
            && !title.is_empty()
            && let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
        {
            tab.title = title.to_string();
            tab.renamed = true;
        }
        self.focus_active_terminal();
    }

    /// Reordena las pestañas mientras se arrastra una: cambia de sitio
    /// cuando el puntero pasa de la mitad de la vecina.
    fn drag_tab(&mut self, ui: &egui::Ui, rects: &[egui::Rect]) {
        let Some(id) = self.tab_drag else {
            return;
        };
        if !ui.input(|i| i.pointer.primary_down()) {
            self.tab_drag = None;
            // Soltada lejos de la barra: a su propia ventana.
            self.drop_tab_out(id);
            return;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        // Sacada de la barra no se reordena: se ofrece desacoplarla.
        if self.drag_tab_out(ui, id, rects) {
            return;
        }
        let (Some(from), Some(pointer)) = (
            self.tabs.iter().position(|t| t.id == id),
            ui.input(|i| i.pointer.latest_pos()),
        ) else {
            return;
        };
        let target = rects.iter().enumerate().find_map(|(i, rect)| {
            let passed = if i > from {
                pointer.x > rect.center().x
            } else {
                pointer.x < rect.center().x
            };
            (i != from && rect.x_range().contains(pointer.x) && passed).then_some(i)
        });
        if let Some(to) = target {
            self.move_tab(from, to);
        }
    }

    /// Mueve una pestaña de posición sin cambiar cuál es la activa.
    fn move_tab(&mut self, from: usize, to: usize) {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        let active = self.tabs.get(self.active).map(|t| t.id);
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if let Some(index) = active.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
            self.active = index;
        }
    }

    fn apply_tab_action(&mut self, action: TabAction) {
        match action {
            TabAction::Rename(i) => {
                if let Some(tab) = self.tabs.get(i) {
                    // (Con el modo presentación empieza vacío, con el
                    // tapado de fondo: sin escribir nada se queda igual.)
                    let text = match crate::mask::on() {
                        true => String::new(),
                        false => tab.title.clone(),
                    };
                    self.tab_rename = Some((tab.id, text, false));
                }
            }
            TabAction::Duplicate(i) => {
                if self.duplicate_container_tab(i) {
                    return;
                }
                let Some(tab) = self.tabs.get(i).filter(|t| tab_strip::offers_duplicate(t)) else {
                    return;
                };
                match (tab.session.clone(), &tab.kind) {
                    // La pantalla del servidor X es única.
                    (None, TabKind::Desktop(_)) => {}
                    (None, _) => self.open_local_terminal(),
                    // Con tmux, el duplicado pregunta en qué sesión entrar.
                    (Some(session), TabKind::Terminal(term)) => {
                        let session = crate::tmux::duplicated(session, &term.tmux);
                        self.open_terminal(session)
                    }
                    (Some(session), TabKind::Sftp(_)) => self.open_sftp(session, None),
                    (Some(session), TabKind::Desktop(_)) => self.open_desktop(session),
                    // Un fichero se edita, se sigue o se compara en una sola
                    // pestaña (y aquí no se llega: no ofrecen duplicarse).
                    (
                        Some(_),
                        TabKind::Editor(_)
                        | TabKind::Follow(_)
                        | TabKind::Diff(_)
                        | TabKind::WhatsNew(_),
                    ) => {}
                }
            }
            TabAction::Console(i) => self.open_console_from_tab(i),
            TabAction::MoveFirst(i) => self.move_tab(i, 0),
            TabAction::MoveLast(i) => self.move_tab(i, self.tabs.len().saturating_sub(1)),
            TabAction::Close(i) => self.request_close(&[i]),
            // (Las sueltas no están en la barra: no se cuentan.)
            TabAction::CloseOthers(i) => {
                let others: Vec<usize> = (0..self.tabs.len())
                    .filter(|j| *j != i && !self.detach.has(self.tabs[*j].id))
                    .collect();
                self.request_close(&others);
            }
            TabAction::CloseRight(i) => {
                let right: Vec<usize> = (i + 1..self.tabs.len())
                    .filter(|j| !self.detach.has(self.tabs[*j].id))
                    .collect();
                self.request_close(&right);
            }
            TabAction::Detach(i) => self.detach_tab(i, None),
            TabAction::OpenSftp(i) => self.open_sftp_from_tab(i),
            TabAction::Browser(i) => self.open_browser_from_tab(i),
            TabAction::Reconnect(i) => self.request_reconnect(i),
            TabAction::StopFollow(i) => self.stop_follow(i),
        }
    }

    /// Todo lo que se puede abrir desde la paleta de órdenes: primero las
    /// pestañas abiertas, luego las acciones y por último los equipos, los
    /// snippets y los túneles.
    fn palette_items(&self) -> Vec<PaletteItem> {
        let mut items = vec![];
        // Los equipos, sus pestañas y sus túneles llevan las etiquetas: la
        // paleta también busca por ellas.
        let tag_labels = crate::tags::labels(&self.tree);
        let with_tags = |detail: String, session: Option<Uuid>| match session {
            Some(id) => detail + &tags_view::palette_suffix(&tag_labels, id),
            None => detail,
        };
        for (index, tab) in self.tabs.iter().enumerate() {
            if index == self.active {
                continue;
            }
            let session = tab.session.as_ref();
            items.push(PaletteItem {
                kind: mark!("Pestaña"),
                label: tab.title.clone(),
                detail: with_tags(
                    session.map(|s| s.target()).unwrap_or_default(),
                    session.map(|s| s.id),
                ),
                action: PaletteAction::SwitchTab(tab.id),
            });
        }
        let has_terminal = matches!(
            self.tabs.get(self.active).map(|t| &t.kind),
            Some(TabKind::Terminal(_))
        );
        let mut command = |label: &str, detail: &str, command: Command| {
            items.push(PaletteItem {
                kind: mark!("Acción"),
                label: label.to_string(),
                detail: detail.to_string(),
                action: PaletteAction::Command(command),
            });
        };
        // Con los atajos asignados (⚙ Ajustes → Teclado).
        let keymap = crate::keymap::current();
        use crate::keymap::Action;
        command(
            tr("Abrir un terminal local"),
            &keymap.label(Action::NewTerminal),
            Command::LocalTerminal,
        );
        if !self.tabs.is_empty() {
            command(
                tr("Cerrar la pestaña"),
                &keymap.label(Action::CloseTab),
                Command::CloseTab,
            );
        }
        if let Some(title) = self.last_closed_title() {
            let detail = format!("{} · {title}", keymap.label(Action::ReopenTab));
            command(
                tr("Reabrir la pestaña cerrada"),
                &detail,
                Command::ReopenTab,
            );
        }
        if has_terminal {
            command(
                tr("Buscar en el terminal"),
                &keymap.label(Action::Search),
                Command::SearchTerminal,
            );
            if let Some(term) = self.active_terminal_view() {
                for (label, detail, action) in term_integration_view::palette_entries(term) {
                    command(label, &detail, action);
                }
            }
            command(
                if self.broadcast.enabled {
                    tr("Desactivar la difusión")
                } else {
                    tr("Activar la difusión: escribir en varios terminales")
                },
                "",
                Command::ToggleBroadcast,
            );
        }
        command(
            if self.split.enabled {
                tr("Quitar la vista dividida")
            } else {
                tr("Vista dividida: varios terminales a la vez")
            },
            "",
            Command::ToggleSplit,
        );
        if self.can_edit_remote() {
            command(
                tr("Editar un fichero remoto…"),
                tr("en una pestaña, sin editor local"),
                Command::EditRemoteFile,
            );
        }
        command(tr("Nuevo equipo…"), tr("nueva sesión"), Command::NewSession);
        command(
            tr("Conexión temporal (no se guarda)…"),
            tr("conecta sin añadir nada al árbol"),
            Command::TempConnect,
        );
        command(tr("Nueva carpeta…"), "", Command::NewFolder);
        command(
            tr("Ejecutar una orden en los equipos de una carpeta…"),
            "",
            Command::RunOnFolder,
        );
        command(
            tr("Panel de estado de los equipos de una carpeta"),
            tr("CPU, memoria, disco y alertas"),
            Command::Dashboard,
        );
        command(tr("Túneles"), tr("gestor de túneles"), Command::Tunnels);
        command(tr("Snippets y atajos"), "", Command::Snippets);
        command(
            tr("Disparadores"),
            tr("avisar o contestar cuando aparezca un texto"),
            Command::Triggers,
        );
        if let Some(recording) = self.active_cast() {
            command(
                if recording {
                    tr("Terminar la grabación de esta sesión")
                } else {
                    tr("Grabar esta sesión")
                },
                "asciicast, .cast",
                Command::ToggleCast,
            );
        }
        command(
            tr("Reproducir una grabación…"),
            "asciicast, .cast",
            Command::PlayCast,
        );
        command(
            tr("Historial de órdenes"),
            tr("las ejecutadas en cada equipo"),
            Command::History,
        );
        command(tr("Claves SSH"), "", Command::Keys);
        command(tr("Temas"), tr("aspecto, colores y letra"), Command::Themes);
        command(tr("Ajustes"), tr("preferencias"), Command::Settings);
        // (Se pone con la pantalla ya compartida: que se llegue sin ratón.)
        command(
            tr("🕶 Modo presentación"),
            &keymap.label(Action::Presentation),
            Command::Presentation,
        );
        command(
            tr("ℹ Acerca de"),
            tr("versión, licencia y buscar actualizaciones"),
            Command::About,
        );
        command(
            tr("✨ Novedades"),
            tr("lo que ha cambiado en cada versión"),
            Command::WhatsNew,
        );
        command(
            tr("Importar equipos o hacer una copia de seguridad"),
            "",
            Command::Transfer,
        );
        command(
            tr("Sincronización entre mis equipos"),
            tr("carpeta cifrada, conflictos"),
            Command::Sync,
        );
        command(
            tr("Carpetas compartidas con compañeros"),
            tr("publicar una carpeta de equipos o seguir la de otro"),
            Command::Shares,
        );
        command(
            tr("Copias programadas de carpetas"),
            tr("copiar una carpeta de un servidor a este equipo cada cierto tiempo"),
            Command::CopyTasks,
        );
        command(
            tr("Ficheros vigilados"),
            tr("avisar si cambia un fichero del servidor"),
            Command::WatchedFiles,
        );
        command(
            tr("Panel de actividad"),
            tr("lo que está pasando ahora mismo, todo junto"),
            Command::Activity,
        );
        command(
            tr("Nueva carpeta de inventario"),
            tr("Ansible, AWS, Azure, Google Cloud o Proxmox"),
            Command::NewInventory,
        );
        command(
            tr("Actualizar las carpetas de inventario"),
            tr("volver a preguntar a sus fuentes"),
            Command::RefreshInventories,
        );
        if self.settings.x_server.embedded {
            command(
                tr("Servidor X: abrir su pestaña"),
                tr("aplicaciones gráficas"),
                Command::XServer,
            );
        }
        if self.vault.is_some() {
            command(
                tr("Bloquear el baúl"),
                tr("contraseñas guardadas"),
                Command::VaultLock,
            );
            command(tr("Ver lo guardado en el baúl"), "", Command::VaultContents);
        } else if Vault::exists(&crate::paths::vault_file()) {
            command(
                tr("Desbloquear el baúl…"),
                tr("contraseñas guardadas"),
                Command::VaultUnlock,
            );
        }
        self.bar_palette_items(&mut items);
        self.workspace_palette_items(&mut items);
        self.greeting_palette_items(&mut items);
        self.detach_palette_items(&mut items);
        for (id, path) in self.tree.session_paths() {
            let Some(session) = self.tree.session(id) else {
                continue;
            };
            items.push(PaletteItem {
                kind: mark!("Equipo"),
                label: path,
                detail: with_tags(
                    format!("{} · {}", session.protocol.label(), session.target()),
                    Some(id),
                ),
                action: PaletteAction::Connect(id),
            });
        }
        if has_terminal {
            for snippet in &self.macros.macros {
                items.push(PaletteItem {
                    kind: mark!("Snippet"),
                    label: snippet.name.clone(),
                    detail: snippet.shortcut.map(|s| s.to_string()).unwrap_or_default(),
                    action: PaletteAction::RunSnippet(snippet.id),
                });
            }
        }
        for tunnel in &self.tunnel_store.tunnels {
            let running = self
                .tunnel_runs
                .get(&tunnel.id)
                .is_some_and(|run| run.running.is_running());
            items.push(PaletteItem {
                kind: mark!("Túnel"),
                label: if running {
                    trf!("Detener {name}", name = tunnel.display_name())
                } else {
                    trf!("Iniciar {name}", name = tunnel.display_name())
                },
                detail: with_tags(tunnel.tunnel.describe(), tunnel.session),
                action: if running {
                    PaletteAction::StopTunnel(tunnel.id)
                } else {
                    PaletteAction::StartTunnel(tunnel.id)
                },
            });
        }
        self.history_palette_items(&mut items);
        items
    }

    fn palette_ui(&mut self, ctx: &egui::Context) {
        let Some(mut palette) = self.palette.take() else {
            return;
        };
        let items = self.palette_items();
        match palette.show(ctx, &items) {
            PaletteResult::Open => self.palette = Some(palette),
            PaletteResult::Closed => self.focus_active_terminal(),
            PaletteResult::Chosen(action) => {
                let before = self.tabs.get(self.active).map(|tab| tab.id);
                // Lo que lleva a una pestaña le da el teclado sin esperar. Lo
                // demás puede abrir una ventana o preguntar algo: entonces lo
                // que se teclee es para ella, y no para la shell de detrás.
                let to_a_tab = matches!(
                    action,
                    PaletteAction::SwitchTab(_)
                        | PaletteAction::Connect(_)
                        | PaletteAction::TypeCommand(_)
                );
                self.run_palette_action(action);
                // Después de la acción: si también lo pidiera la de antes, en
                // el mosaico se lo quedaría la última en pintarse.
                if to_a_tab {
                    self.focus_active_terminal();
                } else {
                    refocus::unless_something_opens(ctx);
                }
                // (La de una ventana suelta tiene el suyo aparte: lo recupera
                // aunque se haya elegido otra pestaña.)
                if let Some(id) = before.filter(|id| self.detach.has(*id)) {
                    self.focus_tab(id);
                }
            }
        }
    }

    fn run_palette_action(&mut self, action: PaletteAction) {
        match action {
            PaletteAction::SwitchTab(id) => {
                if let Some(index) = self.tabs.iter().position(|t| t.id == id) {
                    // (Si va suelta, se trae al frente su ventana.)
                    self.show_tab(index);
                }
            }
            PaletteAction::Connect(id) => {
                if let Some(session) = self.tree.resolved_session(id) {
                    self.selected = Some(id);
                    self.connect(session, None);
                }
            }
            PaletteAction::RunSnippet(id) => self.run_macro(id),
            PaletteAction::StartTunnel(id) => {
                if let Err(e) = self.start_tunnel(id) {
                    self.notify(e, true);
                }
            }
            PaletteAction::StopTunnel(id) => self.stop_tunnel(id),
            PaletteAction::TypeCommand(command) => self.type_in_terminal(&command, false),
            PaletteAction::Command(command) => self.run_command(command),
            PaletteAction::OpenWorkspace(id) => self.request_workspace(id),
        }
    }

    /// Ejecuta una acción de la aplicación (desde la paleta o un atajo).
    fn run_command(&mut self, command: Command) {
        match command {
            Command::LocalTerminal => self.open_local_terminal(),
            Command::EditRemoteFile => self.ask_remote_file(),
            Command::NewSession => self.editor = Some(self.new_session(self.target_folder())),
            Command::TempConnect => self.temp_connect = Some(temp_connect::TempConnect::new()),
            Command::NewFolder => {
                self.folder_editor = Some(FolderEditor::new(self.target_folder()));
            }
            Command::Keys => self.keys_window = Some(KeysWindow::default()),
            Command::Snippets => {
                self.macros_window = Some(MacrosWindow::new(&self.macros, None));
            }
            Command::Triggers => self.open_triggers_window(),
            Command::ToggleCast => self.toggle_active_cast(),
            Command::PlayCast => self.pick_cast(),
            Command::History => self.open_history_window(),
            Command::Tunnels => {
                self.tunnels_window = Some(TunnelsWindow::new(&self.tunnel_store));
            }
            Command::Themes => {
                self.open_themes_window();
            }
            Command::Settings => self.settings_window = Some(SettingsWindow::default()),
            Command::About => self.open_about(),
            Command::WhatsNew => self.open_whats_new(),
            Command::Transfer => self.transfer_window = Some(TransferWindow::default()),
            Command::Sync => self.open_sync_window(),
            Command::Shares => self.open_share_window(),
            Command::CopyTasks => self.open_copy_tasks(),
            Command::WatchedFiles => self.open_watched(),
            Command::Activity => self.open_activity(),
            Command::Greeting => self.greeting_again(),
            Command::NewInventory => {
                self.inventory_action(inventory_view::Action::New(self.target_folder()));
            }
            Command::RefreshInventories => {
                self.inventory_action(inventory_view::Action::RefreshAll)
            }
            Command::SaveWorkspace => self.open_save_workspace(None),
            Command::Workspaces => self.open_workspaces_window(),
            Command::VaultLock => self.vault = None,
            Command::VaultUnlock => {
                self.vault_dialog = Some(VaultDialog::Unlock {
                    password: String::new(),
                    error: None,
                    focus: true,
                });
            }
            Command::RunOnFolder => {
                self.fleet_window = Some(FleetWindow::new(self.target_folder()));
            }
            Command::Dashboard => self.open_dashboard(self.target_folder()),
            Command::VaultContents => {
                if self.vault.is_some() {
                    self.vault_window = Some(Default::default());
                }
            }
            Command::NewSnippet
            | Command::RecordSnippet
            | Command::LocalContainers
            | Command::Containers
            | Command::Browser
            | Command::Console
            | Command::RecordingsFolder
            | Command::VaultPassword
            | Command::VaultCreate => self.run_bar_command(command),
            Command::ToggleSplit => self.split.enabled = !self.split.enabled,
            Command::ToggleBroadcast => self.broadcast.enabled = !self.broadcast.enabled,
            Command::PreviousPrompt | Command::NextPrompt | Command::CopyLastOutput => {
                self.term_integration_command(command)
            }
            Command::SearchTerminal => {
                if let Some(TabKind::Terminal(term)) =
                    self.tabs.get_mut(self.active).map(|t| &mut t.kind)
                {
                    term.open_search();
                }
            }
            Command::CloseTab => {
                if !self.tabs.is_empty() {
                    self.request_close(&[self.active]);
                }
            }
            Command::ReopenTab => self.reopen_closed_tab(),
            // (Las sueltas no cuentan: van en su ventana.)
            Command::NextTab | Command::PreviousTab => {
                self.cycle_tabs(command == Command::NextTab);
            }
            Command::XServer => {
                self.xhost.server();
                if let Some(index) = self.tabs.iter().position(|t| t.x_server) {
                    self.active = index;
                }
            }
            Command::DetachTab | Command::AttachTab => self.detach_command(command),
            Command::Presentation => self.toggle_presentation(),
        }
    }

    /// Con el modo presentación, apunta los nombres que no están en el árbol
    /// ni en las pestañas: así se reconocen también a mitad de un aviso o de
    /// un error (véase [`crate::mask`]).
    fn learn_other_names(&mut self, ctx: &egui::Context) {
        use crate::mask::{self, Kind};
        if !mask::on() {
            self.net_writing = None;
            return;
        }
        for tunnel in &self.tunnel_store.tunnels {
            mask::learn_name(Kind::Host, &tunnel.tunnel.listen_host);
            mask::learn_name(Kind::Host, &tunnel.tunnel.target_host);
        }
        // Un título puesto a mano puede decir cualquier cosa.
        for tab in self.tabs.iter().filter(|tab| tab.renamed) {
            mask::learn_name(Kind::Tab, &tab.title);
        }
        for title in self.closed.own_titles() {
            mask::learn_name(Kind::Tab, title);
        }
        // La red en la que se está, que suele ser la del cliente: el proxy, los
        // perfiles y lo que se ha reconocido de ella.
        net_profile_view::learn_names(ctx, &self.settings, &mut self.net_writing);
        for name in self.net_signals.iter().flat_map(|seen| seen.names()) {
            mask::learn_name(Kind::Host, name);
        }
        // Quien está delante de la pantalla: su nombre va en la ruta de su
        // carpeta personal.
        if let Some(name) = crate::paths::home_dir().file_name() {
            mask::learn_name(Kind::User, &name.to_string_lossy());
        }
        self.workspaces.learn_names();
        if let Some(prompt) = &self.rdp_prompt {
            mask::learn_session(&prompt.session);
        }
        self.org.learn_names();
    }

    /// Pone o quita el modo presentación y lo avisa en la barra de estado
    /// (véase [`crate::mask`]). El ajuste se guarda: una grabación no se
    /// queda al descubierto si hay que reiniciar a media reunión.
    fn toggle_presentation(&mut self) {
        self.settings.presentation = !self.settings.presentation;
        crate::mask::set(self.settings.presentation);
        if let Err(e) = self.settings.save(&crate::paths::settings_file()) {
            self.notify(
                trf!(
                    "No se pudieron guardar las preferencias: {error}",
                    error = format!("{e:#}")
                ),
                true,
            );
        }
        self.notify(
            if self.settings.presentation {
                tr(
                    "🕶 Modo presentación puesto: los nombres de los equipos, los usuarios y las \
                    direcciones salen tapados",
                )
            } else {
                tr("Modo presentación quitado: se vuelven a ver los nombres de verdad")
            }
            .to_string(),
            false,
        );
    }

    /// Modo del sistema (`Some(true)`: oscuro) si el tema lo sigue y se ha
    /// podido averiguar. (No se usa lo que diga la librería de ventanas: como
    /// la ventana lleva el modo del tema, podría devolvernos el nuestro.)
    fn system_dark(&self) -> Option<bool> {
        if self.settings.theme_auto {
            self.system_theme.dark()
        } else {
            None
        }
    }

    /// Nombre del tema que toca ahora.
    fn active_theme(&self) -> &str {
        self.settings.active_theme(self.system_dark())
    }

    fn open_themes_window(&mut self) {
        self.themes_window = Some(ThemesWindow::new(self.active_theme()));
    }

    /// Aplica el tema que toca si no es el que está puesto. Se llama en
    /// cada fotograma: con el tema automático, además, vuelve a preguntar
    /// al sistema de vez en cuando.
    fn sync_theme(&mut self, ctx: &egui::Context) {
        if self.settings.theme_auto {
            self.system_theme.refresh();
            // Aunque no pase nada en la ventana, se mira cada cierto tiempo.
            ctx.request_repaint_after(crate::system_theme::IDLE_INTERVAL);
        }
        let wanted = self.active_theme();
        if self.applied_theme.as_deref() != Some(wanted) {
            let wanted = wanted.to_string();
            if let Some(theme) = self.themes.get(&wanted) {
                theme.apply(ctx);
            }
            self.applied_theme = Some(wanted);
        }
    }

    /// Pone en vigor el proxy de salida, con la contraseña que haya en el
    /// baúl: el del perfil de red activo o, sin perfil, el de los ajustes
    /// (véase `crate::net_profile`). Se llama en cada fotograma: solo actúa
    /// si algo ha cambiado (los ajustes, el perfil, o el baúl al abrirse o
    /// bloquearse).
    fn sync_proxy(&mut self) {
        let (proxy, key) = crate::net_profile::proxy_of(&self.settings);
        let wanted = proxy.is_active().then(|| crate::proxy::ProxyConfig {
            settings: proxy.clone(),
            password: self
                .vault
                .as_ref()
                .and_then(|v| v.get(&key))
                .map(str::to_string),
        });
        if wanted != self.applied_proxy {
            crate::proxy::set(wanted.clone());
            self.applied_proxy = wanted;
        }
    }

    /// Pone en vigor con qué se conecta: el perfil de red, el proxy y el
    /// agente. Va antes de abrir ninguna conexión en un fotograma.
    fn sync_connecting(&mut self) {
        self.sync_net_profile();
        self.sync_proxy();
        let (agent, agent_path) = crate::net_profile::agent_of(&self.settings);
        crate::agent::set_choice(agent);
        crate::agent::set_path(agent_path);
    }

    /// Bloquea el baúl tras un rato sin actividad y muestra su visor.
    fn vault_guard(&mut self, ctx: &egui::Context) {
        self.sync_proxy();
        let active = ctx.input(|i| {
            !i.events.is_empty() || i.pointer.any_down() || i.pointer.delta() != egui::Vec2::ZERO
        });
        if active {
            self.last_activity = Instant::now();
        }
        self.vault_autolock(ctx);
        if let Some(window) = &mut self.vault_window {
            let open = match &mut self.vault {
                Some(vault) => window.show(ctx, vault, &mut self.tree),
                None => false,
            };
            let deleted = window.credentials.take_deleted();
            self.forget_deleted_credentials(deleted);
            if !open {
                self.vault_window = None;
                self.focus_active_terminal();
            }
        }
    }

    /// Bloquea el baúl si ya lleva su rato sin actividad.
    fn vault_autolock(&mut self, ctx: &egui::Context) {
        let minutes = self.settings.vault_autolock;
        if minutes == 0 || self.vault.is_none() {
            return;
        }
        let limit = Duration::from_secs(u64::from(minutes) * 60);
        let idle = self.last_activity.elapsed();
        if idle >= limit {
            self.vault = None;
            self.vault_window = None;
            self.notify(tr("Baúl bloqueado por inactividad"), false);
            // El estado ya se ha pintado en este fotograma: hace falta otro
            // para que se vea el cambio.
            ctx.request_repaint();
        } else {
            // Sin actividad no habría otro fotograma en el que mirarlo.
            ctx.request_repaint_after((limit - idle).min(Duration::from_secs(30)));
        }
    }

    fn fleet_window_ui(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.fleet_window.take() else {
            return;
        };
        let (open, request) = window.show(ctx, &self.tree, &self.macros);
        if let FleetRequest::Start {
            sessions,
            command,
            parallel,
            timeout_secs,
        } = request
        {
            let now = chrono::Local::now();
            let mut jobs = vec![];
            let mut problem = None;
            for id in sessions {
                let Some(session) = self.tree.resolved_session(id) else {
                    continue;
                };
                match self.endpoint_for(&session) {
                    Ok(endpoint) => {
                        let context = crate::macros::SnippetContext {
                            host: session.host.trim().to_string(),
                            port: session.port.to_string(),
                            user: session.username.trim().to_string(),
                            name: session.display_name(),
                        };
                        jobs.push(crate::fleet::HostJob {
                            id,
                            name: session.display_name(),
                            endpoint,
                            command: crate::macros::expand(&command, &context, &[], now),
                        });
                    }
                    Err(e) => problem = Some(format!("{}: {e}", session.display_name())),
                }
            }
            if let Some(problem) = problem {
                self.notify(problem, true);
            }
            if !jobs.is_empty() {
                window.run = Some(crate::fleet::run(
                    self.rt.handle(),
                    jobs,
                    self.prompter.clone(),
                    parallel,
                    Duration::from_secs(timeout_secs),
                ));
            }
        }
        if open {
            self.fleet_window = Some(window);
        } else {
            self.focus_active_terminal();
        }
    }

    /// Detiene un túnel del gestor.
    fn stop_tunnel(&mut self, id: Uuid) {
        if let Some(run) = self.tunnel_runs.get_mut(&id) {
            run.running.stop();
            run.retry = None;
            // Un reintento pendiente no deja nada que parar.
            if !run.running.is_running() {
                run.running.state = RunState::Stopped;
            }
        }
    }

    /// Cerrar esta pestaña interrumpe algo: una sesión remota conectada, un
    /// escritorio o aplicaciones gráficas abiertas.
    fn tab_is_live(&self, tab: &Tab) -> bool {
        match &tab.kind {
            TabKind::Terminal(term) => {
                (tab.session.is_some() && term.is_connected()) || self.uploads.busy(tab.id)
            }
            TabKind::Desktop(_) if tab.x_server => self
                .xhost
                .running()
                .is_some_and(|server| server.client_count() > 0),
            TabKind::Desktop(view) => view.state == DesktopState::Connected,
            TabKind::Sftp(view) => view.is_transferring(),
            // (Los cambios sin guardar tienen su propia pregunta.)
            TabKind::Editor(view) => view.is_saving(),
            // Seguir un fichero solo lee: cerrar la pestaña no interrumpe
            // nada (deja de leerse y ya). Una comparación, solo mientras
            // copia de un lado al otro.
            TabKind::Follow(_) => false,
            TabKind::Diff(view) => view.is_copying(),
            TabKind::WhatsNew(_) => false,
        }
    }

    /// Cierra las pestañas indicadas; si alguna tiene una sesión viva y los
    /// ajustes lo piden, pregunta antes.
    fn request_close(&mut self, indices: &[usize]) {
        if self.unsaved_guard(indices) {
            return;
        }
        let tabs: Vec<&Tab> = indices.iter().filter_map(|i| self.tabs.get(*i)).collect();
        let ids: Vec<u64> = tabs.iter().map(|t| t.id).collect();
        let live: Vec<String> = tabs
            .iter()
            .filter(|t| self.tab_is_live(t))
            .map(|t| t.title.clone())
            .collect();
        let live = if self.settings.confirm_close {
            live
        } else {
            vec![]
        };
        // Lo que no ha llegado al servidor se dice siempre.
        let unsent = Self::unsent_edits(tabs.iter().copied(), true);
        if live.is_empty() && unsent.is_empty() {
            self.close_tabs(&ids);
        } else {
            self.pending_close = Some(PendingClose {
                title: tabs.first().map(|t| t.title.clone()).unwrap_or_default(),
                ids,
                live,
                unsent,
                focused: false,
            });
        }
    }

    fn close_tabs(&mut self, ids: &[u64]) {
        for id in ids {
            if let Some(index) = self.tabs.iter().position(|t| t.id == *id) {
                self.close_tab(index);
            }
        }
    }

    /// Pregunta antes de cerrar pestañas con sesiones vivas o con cambios
    /// sin subir. El foco va a «Cancelar»: una tecla pulsada de más no cierra
    /// nada (ni llega al terminal).
    fn close_confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(pending) = &mut self.pending_close else {
            return;
        };
        let mut decision = None;
        egui::Modal::new(egui::Id::unique("close_confirm")).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(400.0);
            match (pending.ids.len(), pending.live.as_slice()) {
                (1, [title]) => {
                    let title = crate::mask::names(title);
                    ui.heading(trf!("¿Cerrar «{title}»?", title));
                    ui.label(tr(
                        "Tiene una sesión conectada o transferencias a medias: lo que esté en \
                         marcha se interrumpirá.",
                    ));
                }
                (1, []) => {
                    let title = crate::mask::names(&pending.title);
                    ui.heading(trf!("¿Cerrar «{title}»?", title));
                }
                (total, []) => {
                    ui.heading(trf!("¿Cerrar {total} pestañas?", total));
                }
                (total, live) => {
                    ui.heading(trf!("¿Cerrar {total} pestañas?", total));
                    ui.label(trf!(
                        "{n} de ellas tienen sesiones conectadas o transferencias a medias; lo \
                         que esté en marcha se interrumpirá:",
                        n = live.len()
                    ));
                    for title in live.iter().take(8) {
                        ui.label(format!("  • {}", crate::mask::names(title)));
                    }
                    if live.len() > 8 {
                        ui.weak(trf!("  … y {n} más", n = live.len() - 8));
                    }
                }
            }
            sftp_outage::unsent_ui(ui, &pending.unsent);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Cerrar")).clicked() {
                    decision = Some(true);
                }
                let cancel = ui.button(tr("Cancelar"));
                if !pending.focused {
                    cancel.request_focus();
                    pending.focused = true;
                }
                if cancel.clicked() || modal::pressed(ui, egui::Key::Escape) {
                    decision = Some(false);
                }
            });
        });
        if let Some(close) = decision {
            let pending = self.pending_close.take();
            if close && let Some(pending) = pending {
                self.close_tabs(&pending.ids);
            }
            self.focus_active_terminal();
        }
    }

    /// Sesiones conectadas y túneles en marcha: lo que se perdería al salir.
    fn live_counts(&self) -> (usize, usize) {
        let sessions = self.tabs.iter().filter(|t| self.tab_is_live(t)).count();
        let tunnels = self
            .tunnel_runs
            .values()
            .filter(|run| run.running.is_running())
            .count();
        (sessions, tunnels)
    }

    /// Al pedir el cierre de la ventana con sesiones vivas, o con ficheros
    /// editados sin guardar o sin subir, no se cierra: queda puesta la
    /// pregunta, con la ventana delante.
    fn hold_quit(&mut self, ctx: &egui::Context) {
        let mut held = self.unsaved_quit_guard(ctx);
        let closing = ctx.input(|i| i.viewport().close_requested());
        if closing && !held && !self.quit_confirmed {
            let (sessions, tunnels) = self.live_counts();
            let live = self.settings.confirm_close && sessions + tunnels > 0;
            if live || !Self::unsent_edits(&self.tabs, true).is_empty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.pending_quit.get_or_insert(false);
                held = true;
            }
        }
        if held {
            bring_to_front(ctx);
        } else if closing {
            // Al salir de verdad, los navegadores tunelizados se cierran con
            // su túnel. (No se deja a lo que haga la librería de ventanas al
            // terminar: la ventana del navegador es un programa aparte.)
            self.discard_temporary_browsers();
            self.browsers.clear();
        }
    }

    /// Eso mismo, con su pregunta.
    fn quit_guard(&mut self, ctx: &egui::Context) {
        self.hold_quit(ctx);
        if self.pending_quit.is_none() {
            return;
        }
        let (sessions, tunnels) = self.live_counts();
        // (Con la pregunta delante lo pendiente puede acabar de subirse.)
        let unsent = Self::unsent_edits(&self.tabs, false);
        let Some(focused) = &mut self.pending_quit else {
            return;
        };
        let mut decision = None;
        egui::Modal::new(egui::Id::unique("quit_confirm")).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(400.0);
            ui.heading(tr("¿Salir de GodRemote?"));
            let sessions = match sessions {
                0 => None,
                1 => Some(tr("1 pestaña con una sesión o transferencias en curso").to_string()),
                n => Some(trf!(
                    "{n} pestañas con sesiones o transferencias en curso",
                    n
                )),
            };
            let tunnels = match tunnels {
                0 => None,
                1 => Some(tr("1 túnel en marcha").to_string()),
                n => Some(trf!("{n} túneles en marcha", n)),
            };
            // Frases enteras: cada idioma las ordena a su manera.
            let what = match (sessions, tunnels) {
                (Some(sessions), Some(tunnels)) => {
                    trf!("{sessions} y {tunnels}", sessions, tunnels)
                }
                (Some(one), None) | (None, Some(one)) => one,
                (None, None) => String::new(),
            };
            if !what.is_empty() {
                ui.label(trf!("Hay {what}: se cerrarán.", what));
            }
            sftp_outage::unsent_ui(ui, &unsent);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Salir")).clicked() {
                    decision = Some(true);
                }
                let cancel = ui.button(tr("Cancelar"));
                if !*focused {
                    cancel.request_focus();
                    *focused = true;
                }
                if cancel.clicked() || modal::pressed(ui, egui::Key::Escape) {
                    decision = Some(false);
                }
            });
        });
        match decision {
            Some(true) => {
                self.pending_quit = None;
                self.quit_confirmed = true;
                // Las pestañas cerradas no sobreviven a la sesión.
                self.closed.clear();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(false) => {
                self.pending_quit = None;
                self.focus_active_terminal();
            }
            None => {}
        }
    }

    /// Cierra una pestaña y deja el teclado en la que quede activa.
    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let active = self.tabs.get(self.active).map(|t| t.id);
        // Para poder reabrirla (véase `tab_strip::ClosedTab`).
        self.remember_closed(index);
        let closed = self.tabs.remove(index);
        self.tell_unsent(&closed);
        if closed.x_server {
            // Cerrar su pestaña para el servidor X (y sus aplicaciones);
            // volverá a arrancar con la siguiente.
            self.xhost.stop();
        }
        self.broadcast.chosen.remove(&closed.id);
        self.split.chosen.remove(&closed.id);
        // Lo que se estuviera subiendo a este equipo se corta con ella.
        self.uploads.forget(closed.id);
        // El navegador que salió de esta pestaña se cierra con ella (y el
        // de una conexión temporal se va del todo).
        self.discard_browser_of(&closed);
        self.close_browsers_of_tab(closed.id);
        if self
            .tab_rename
            .as_ref()
            .is_some_and(|(id, ..)| *id == closed.id)
        {
            self.tab_rename = None;
        }
        // Si se cierra otra, la activa sigue siendo la misma.
        if let Some(index) = active
            .filter(|id| *id != closed.id)
            .and_then(|id| self.tabs.iter().position(|t| t.id == id))
        {
            self.active = index;
            self.focus_active_terminal();
            return;
        }
        if let Some(under) = self.under_whats_new(&closed) {
            self.active = under;
        } else if self.active >= index && self.active > 0 {
            self.active -= 1;
        }
        self.focus_active_terminal();
    }

    /// Vista dividida: los terminales de `tiles` repartidos en mosaico.
    fn split_view_ui(&mut self, ui: &mut egui::Ui, tiles: &[usize]) {
        let area = ui.available_rect_before_wrap();
        let (columns, rows) = split_grid(tiles.len(), self.split.columns);
        let gap = 4.0;
        let tile = egui::vec2(
            (area.width() - gap * (columns - 1) as f32) / columns as f32,
            (area.height() - gap * (rows - 1) as f32) / rows as f32,
        );
        let receivers = self
            .tabs
            .iter()
            .filter(|t| matches!(t.kind, TabKind::Terminal(_)) && self.broadcast.includes(t.id))
            .count();
        let accent = ui.visuals().selection.bg_fill;
        // El activo acaba de pedir el teclado (una pestaña recién abierta):
        // quien lo tenga todavía no vuelve a ser el activo. Si no, un diálogo
        // que saliera en ese instante lo dejaría así.
        let handing_over = matches!(
            self.tabs.get(self.active).map(|t| &t.kind),
            Some(TabKind::Terminal(term)) if term.awaits_focus()
        );
        let mut mirrored: Option<(u64, Vec<TermInput>)> = None;
        let mut focused = None;
        let mut maximize = None;
        let mut reconnect = None;
        let mut close = None;
        let mut allow = None;
        let mut bar_request = None;
        for (n, &index) in tiles.iter().enumerate() {
            let rect = egui::Rect::from_min_size(
                area.min
                    + egui::vec2(
                        (n % columns) as f32 * (tile.x + gap),
                        (n / columns) as f32 * (tile.y + gap),
                    ),
                tile,
            );
            let is_active = index == self.active;
            let Some(tab) = self.tabs.get_mut(index) else {
                continue;
            };
            let tab_id = tab.id;
            let offer = old_algorithms_view::offer(tab, &self.tree);
            let TabKind::Terminal(term) = &mut tab.kind else {
                continue;
            };
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.push_id(("tile", tab_id), |ui| {
                    // Cabecera compacta: estado, nombre y botones.
                    let header = ui.horizontal(|ui| {
                        let color = match term.state {
                            ConnState::Connecting => warn_color(),
                            ConnState::Connected => ok_color(),
                            ConnState::Closed(_) => ui.visuals().error_fg_color,
                        };
                        status_dot(ui, color);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").on_hover_text(tr("Cerrar")).clicked() {
                                close = Some(index);
                            }
                            if ui
                                .small_button("⛶")
                                .on_hover_text(tr("Ver solo este terminal"))
                                .clicked()
                            {
                                maximize = Some(index);
                            }
                            if matches!(term.state, ConnState::Closed(_))
                                && tab.session.is_some()
                                && ui
                                    .small_button("⟳")
                                    .on_hover_text(tr("Reconectar"))
                                    .clicked()
                            {
                                reconnect = Some(index);
                            }
                            if let Some(offer) = offer
                                && offer.small_button(ui)
                            {
                                allow = Some((tab_id, offer));
                            }
                            old_algorithms_view::terminal_badge(ui, term);
                            if notes_view::tab_button(ui, tab.session.as_ref().map(|s| s.id)) {
                                term.request_focus();
                            }
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let mut title =
                                        RichText::new(crate::mask::names(&tab.title).into_owned());
                                    if is_active {
                                        title = title.strong();
                                    }
                                    let label = ui.add(
                                        egui::Label::new(title)
                                            .truncate()
                                            .sense(egui::Sense::click()),
                                    );
                                    if label.double_clicked() {
                                        maximize = Some(index);
                                    } else if label.clicked() {
                                        term.request_focus();
                                        focused = Some(index);
                                    }
                                },
                            );
                        });
                    });
                    refocus::bar(ui, header.response.rect, Some(tab_id));
                    // Terminal y, si cabe, la barra de información.
                    let body = ui.available_rect_before_wrap();
                    let bar = tab
                        .session
                        .as_ref()
                        .filter(|s| wants_server_bar(&self.settings.server_bar, s))
                        .filter(|_| body.height() > 200.0);
                    let bar_height = match bar {
                        Some(_) => server_bar::height(ui),
                        None => 0.0,
                    };
                    let mut term_rect = body;
                    term_rect.max.y -= bar_height;
                    // Con la difusión activa, el terminal que tenga el
                    // teclado anota lo que se escribe para los demás.
                    let sending = self.broadcast.includes(tab_id) && receivers > 1;
                    term.mirror = sending.then(Vec::new);
                    if !is_active && term.is_unseen() {
                        // Lo pide desde que se abrió, y ya se está usando otro.
                        term.yield_focus();
                    }
                    ui.scope_builder(egui::UiBuilder::new().max_rect(term_rect), |ui| term.ui(ui));
                    if let Some(inputs) = term.mirror.take().filter(|i| !i.is_empty()) {
                        mirrored = Some((tab_id, inputs));
                    }
                    if term.has_focus && !is_active && !handing_over {
                        focused = Some(index);
                    }
                    // Marco: el de aviso si se escribe para varios; si no,
                    // el del terminal que tiene el teclado.
                    let frame = if sending {
                        Some(warn_color())
                    } else if is_active {
                        Some(accent)
                    } else {
                        None
                    };
                    if let Some(color) = frame {
                        ui.painter().rect_stroke(
                            term_rect,
                            0.0,
                            egui::Stroke::new(2.0, color),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if let Some(session) = bar {
                        let mut bar_rect = body;
                        bar_rect.min.y = term_rect.max.y;
                        ui.scope_builder(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
                            if let Some(request) = server_bar::show(
                                ui,
                                &self.tree,
                                &self.settings.server_bar,
                                session,
                                term.monitor.as_ref(),
                            ) {
                                bar_request = Some((session.clone(), request));
                            }
                        });
                        refocus::bar(ui, bar_rect, Some(tab_id));
                    }
                });
            });
        }
        if let Some((source, inputs)) = mirrored {
            self.mirror_to_group(source, &inputs);
        }
        if let Some(index) = focused {
            self.active = index;
        }
        // (Quien se queda con el teclado es el botón: pasa a su terminal.)
        if let Some(index) = reconnect {
            self.active = index;
            self.reconnect_tab_now(index);
        }
        if let Some((tab, offer)) = allow {
            if let Some(index) = self.tabs.iter().position(|t| t.id == tab) {
                self.active = index;
            }
            self.allow_old_algorithms(tab, offer);
        }
        if let Some(index) = maximize {
            self.active = index;
            self.split.enabled = false;
            self.focus_active_terminal();
        }
        if let Some(index) = close {
            self.request_close(&[index]);
        }
        if let Some((session, request)) = bar_request {
            self.server_bar_request(&session, request);
        }
    }

    fn focus_active_terminal(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.request_focus();
        }
    }

    /// Se ha contestado una pregunta que salió sola: el teclado, a quien lo
    /// tenía (se podía estar escribiendo en la ficha de un equipo) o, si no lo
    /// tenía nadie, a la pestaña activa.
    fn refocus_after_question(&mut self, ctx: &egui::Context) {
        if !modal::give_back(ctx) {
            self.focus_active_terminal();
        }
    }

    /// El teclado, a la pestaña `id` (o a la activa, si ya se ha cerrado).
    fn focus_tab(&mut self, id: u64) {
        let index = self.tab_index(id).unwrap_or(self.active);
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.request_focus();
        }
    }

    /// Tras usar una barra de esta ventana, el teclado vuelve a su pestaña
    /// (véase `refocus`).
    fn refocus_after_bars(&mut self, ctx: &egui::Context) {
        match refocus::due(ctx) {
            Some(Some(id)) => self.focus_tab(id),
            Some(None) => self.focus_active_terminal(),
            None => {}
        }
    }

    /// Terminal conectado de la pestaña activa, si lo hay.
    fn active_terminal(&mut self) -> Option<&mut TerminalView> {
        match self.tabs.get_mut(self.active).map(|t| &mut t.kind) {
            Some(TabKind::Terminal(t)) if t.is_connected() => Some(t),
            _ => None,
        }
    }

    /// Repite en los demás terminales del grupo de difusión lo que se ha
    /// introducido en la pestaña `source`.
    fn mirror_to_group(&mut self, source: u64, inputs: &[TermInput]) {
        if inputs.is_empty() || !self.broadcast.includes(source) {
            return;
        }
        for tab in &mut self.tabs {
            if tab.id == source || !self.broadcast.includes(tab.id) {
                continue;
            }
            if let TabKind::Terminal(term) = &mut tab.kind {
                for input in inputs {
                    term.apply_input(input);
                }
            }
        }
    }

    /// Lanza un snippet. Si tiene preguntas (`{{?…}}`) se piden antes sus
    /// valores.
    fn run_macro(&mut self, id: Uuid) {
        if self.active_terminal().is_none() {
            return self.notify(
                tr("Abre un terminal conectado para lanzar el snippet"),
                true,
            );
        }
        let Some(snippet) = self.macros.macros.iter().find(|m| m.id == id) else {
            return;
        };
        let questions = crate::macros::questions(&snippet.text);
        if questions.is_empty() {
            self.launch_snippet(id, &[]);
        } else {
            self.snippet_prompt = Some(SnippetPrompt {
                id,
                name: snippet.name.clone(),
                answers: questions,
                focused: false,
            });
        }
    }

    /// Envía un snippet al terminal activo y, con la difusión activa, a los
    /// demás terminales del grupo. Las variables se sustituyen con los
    /// datos de cada terminal.
    fn launch_snippet(&mut self, id: Uuid, answers: &[(String, String)]) {
        let Some(text) = self
            .macros
            .macros
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.text.clone())
        else {
            return;
        };
        let now = chrono::Local::now();
        let Some(source) = self.tabs.get(self.active).map(|t| t.id) else {
            return;
        };
        let broadcasting = self.broadcast.includes(source);
        for tab in &mut self.tabs {
            let is_source = tab.id == source;
            if !is_source && !(broadcasting && self.broadcast.includes(tab.id)) {
                continue;
            }
            let context = snippet_context(tab);
            let TabKind::Terminal(term) = &mut tab.kind else {
                continue;
            };
            let expanded = crate::macros::expand(&text, &context, answers, now);
            let bytes = crate::macros::decode(&expanded);
            if is_source {
                term.send_macro(bytes);
                term.request_focus();
            } else {
                term.apply_input(&TermInput::Bytes(bytes));
            }
        }
    }

    /// Diálogo que pide los valores de las preguntas de un snippet.
    fn snippet_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(prompt) = &mut self.snippet_prompt else {
            return;
        };
        let mut launch = false;
        let mut cancel = false;
        egui::Modal::new(egui::Id::unique("snippet_prompt")).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(420.0);
            ui.heading(trf!(
                "Lanzar «{name}»",
                name = crate::mask::names(&prompt.name)
            ));
            egui::Grid::new("snippet_prompt_grid")
                .num_columns(2)
                .show(ui, |ui| {
                    for (i, (label, value)) in prompt.answers.iter_mut().enumerate() {
                        ui.label(crate::mask::names(label));
                        // (Con el modo presentación, un valor que ya viene
                        // puesto no se destapa solo: hay que pulsarlo.)
                        let covered = crate::mask::on() && !value.is_empty();
                        let response =
                            util::masked_field(ui, value, crate::mask::foreign, |field| {
                                field.desired_width(280.0)
                            });
                        if i == 0 && !prompt.focused {
                            if !covered {
                                response.request_focus();
                            }
                            prompt.focused = true;
                        }
                        ui.end_row();
                    }
                });
            let enter = modal::pressed(ui, egui::Key::Enter);
            ui.horizontal(|ui| {
                if ui.button(tr("▶ Lanzar")).clicked() || enter {
                    launch = true;
                }
                if ui.button(tr("Cancelar")).clicked() || modal::pressed(ui, egui::Key::Escape) {
                    cancel = true;
                }
            });
        });
        if launch {
            if let Some(prompt) = self.snippet_prompt.take() {
                self.launch_snippet(prompt.id, &prompt.answers);
            }
            self.focus_active_terminal();
        } else if cancel {
            self.snippet_prompt = None;
            self.focus_active_terminal();
        }
    }

    /// Lanza el snippet cuyo atajo se acaba de pulsar. Solo con el foco en
    /// un terminal conectado: en un diálogo o un campo de texto las teclas
    /// son de quien las está usando.
    fn dispatch_shortcuts(&mut self, ctx: &egui::Context) {
        if self.macros_window.is_some()
            || self.recorded_macro.is_some()
            || self.snippet_prompt.is_some()
            || self
                .settings_window
                .as_ref()
                .is_some_and(SettingsWindow::capturing)
        {
            return;
        }
        // Los atajos de la aplicación valen con el foco en cualquier parte,
        // salvo con una pregunta en pantalla.
        let asking = self.palette.is_some()
            || self.pending_close.is_some()
            || self.pending_reconnect.is_some()
            || self.pending_quit.is_some()
            || self.vault_dialog.is_some()
            || self.editors.asking()
            || self.launch.asking()
            || !self.prompts.is_empty()
            // (Cualquier otra: todas van en un diálogo modal.)
            || ctx.memory(|m| m.top_modal_layer().is_some());
        let keymap = crate::keymap::current();
        if self.settings.app_shortcuts
            && !asking
            && let Some(action) = ctx.input_mut(|i| keymap.take_app_action(&mut i.events))
        {
            use crate::keymap::Action;
            // Con un menú abierto, el terminal al que se vaya no oiría nada.
            egui::Popup::close_all(ctx);
            self.run_command(match action {
                Action::Palette => {
                    self.palette = Some(Palette::default());
                    return;
                }
                Action::NextTab => Command::NextTab,
                Action::PreviousTab => Command::PreviousTab,
                Action::NewTerminal => Command::LocalTerminal,
                Action::CloseTab => Command::CloseTab,
                Action::ReopenTab => Command::ReopenTab,
                Action::Browser => Command::Browser,
                Action::Presentation => Command::Presentation,
                Action::Activity => Command::Activity,
                // (Las del terminal las atiende él.)
                _ => return,
            });
            return;
        }
        let in_terminal = matches!(
            self.tabs.get(self.active).map(|t| &t.kind),
            Some(TabKind::Terminal(t)) if t.is_connected() && t.has_focus
        );
        if !in_terminal {
            return;
        }
        let triggered = ctx.input_mut(|i| self.macros.triggered(&mut i.events));
        if let Some(id) = triggered {
            self.run_macro(id);
        }
    }

    /// La ficha que sale de la caja de conexión rápida: `usuario@host`, o
    /// una orden `ssh` pegada entera (`util::parse_quick_connect`, que solo
    /// la lee). Lo que la orden pide y no se ha podido usar se avisa; si
    /// pedía un salto, se busca el equipo del árbol que lo sea.
    /// Con `complain`, un error se dice; si no (al abrir una ficha de
    /// conexión temporal, donde la caja puede estar vacía), se calla.
    fn quick_session(&mut self, protocol: Protocol, complain: bool) -> Option<Session> {
        let parsed = util::parse_quick_connect(&self.quick_connect, protocol);
        let mut parsed = match parsed {
            Ok(parsed) => parsed,
            Err(e) => {
                if complain {
                    self.notify(e, true);
                }
                return None;
            }
        };
        parsed.resolve_jump(&self.tree);
        // Todos en un aviso: en la barra de estado solo cabe uno.
        if !parsed.warnings.is_empty() {
            self.notify(parsed.warnings.join(" · "), false);
        }
        Some(parsed.session)
    }

    /// Las preguntas de lo que se sube al soltarlo sobre la pestaña de un
    /// terminal: la carpeta de inicio cuando no se sabe en qué carpeta está
    /// el terminal, y qué hacer con un destino que ya existe.
    fn term_drop_ui(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let (tab, title) = (tab.id, crate::mask::names(&tab.title).into_owned());
        self.uploads.conflict_ui(ctx, tab);
        let Some((home, count)) = self.uploads.asking_home(tab) else {
            return;
        };
        let id = egui::Id::unique("godremote_term_drop_home");
        if !modal::turn(ctx, id) {
            return;
        }
        let mut decision = None;
        egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(440.0);
            ui.heading(tr("¿A qué carpeta se sube?"));
            ui.label(trf!(
                "«{pestana}» no dice en qué carpeta está, así que no se puede adivinar. Se \
                 pueden subir las {n} cosas soltadas a tu carpeta de inicio.",
                pestana = title,
                n = count
            ));
            ui.add_space(4.0);
            ui.label(RichText::new(crate::mask::names(&home)).strong());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Subir a la carpeta de inicio")).clicked() {
                    decision = Some(true);
                }
                let cancel = ui.button(tr("Cancelar"));
                if cancel.clicked() || modal::pressed(ui, egui::Key::Escape) {
                    decision = Some(false);
                }
            });
        });
        if let Some(yes) = decision {
            self.uploads.answer_home(tab, yes);
        }
    }

    /// Pide la contraseña de sudo para abrir una shell de root en una
    /// pestaña («⬆ Elevar a root»), con la misma pregunta que usa el
    /// explorador. La respuesta llega al terminal por un canal y no se
    /// guarda en ningún sitio: se usa y se olvida.
    fn ask_root_password(&mut self, tab: u64) {
        let (mut tx, rx) = tokio::sync::oneshot::channel();
        let prompter = self.prompter.clone();
        let title = tr("Contraseña de sudo").to_string();
        let message = tr(
            "sudo pide la contraseña para abrir una shell de root en esta pestaña. No se \
             guarda: se usa y se olvida.",
        )
        .to_string();
        self.rt.handle().spawn(async move {
            let answer = tokio::select! {
                answer = prompter.secret(&title, &message, false, false) => answer,
                // El terminal ya no la quiere: la pregunta se quita.
                () = tx.closed() => return,
            };
            let _ = tx.send(answer.map(|answer| answer.value));
        });
        if let Some(TabKind::Terminal(term)) = self
            .tabs
            .iter_mut()
            .find(|t| t.id == tab)
            .map(|t| &mut t.kind)
        {
            term.root_asking(rx);
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.18);
            ui.label(RichText::new("GodRemote").size(34.0).strong());
            ui.weak(if crate::HAS_FTP {
                tr("Gestor de conexiones remotas · SSH · SFTP · FTP · RDP · VNC · Telnet · Serie")
            } else {
                tr("Gestor de conexiones remotas · SSH · SFTP · RDP · VNC · Telnet · Serie")
            });
            ui.add_space(24.0);
            ui.label(tr("Conexión rápida"));
            let mut go = None;
            ui.allocate_ui(egui::vec2(520.0, 28.0), |ui| {
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.quick_connect)
                            .hint_text(tr("usuario@host[:puerto]"))
                            .desired_width(300.0),
                    );
                    let resp = util::hover_unless_typing(
                        resp,
                        tr("También vale una orden ssh pegada entera («ssh -p 2222 -i \
                            ~/.ssh/clave ana@equipo»): se lee, nunca se ejecuta."),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        go = Some(Protocol::Ssh);
                    }
                    for p in Protocol::ALL {
                        if p != Protocol::Serial && ui.button(p.label()).clicked() {
                            go = Some(p);
                        }
                    }
                });
            });
            if let Some(protocol) = go
                && let Some(session) = self.quick_session(protocol, true)
            {
                self.connect(session, None);
            }
            ui.add_space(8.0);
            // La ficha completa de una conexión que no se guarda: empieza
            // con lo que haya escrito aquí, si vale.
            if ui
                .button(tr("⌛ Conexión temporal (no se guarda)…"))
                .on_hover_text(tr(
                    "Una ficha con todo lo de un equipo (autenticación, saltos, túneles…) que \
                     conecta sin añadir nada al árbol",
                ))
                .clicked()
            {
                let start = self.quick_session(Protocol::Ssh, false).unwrap_or_default();
                self.temp_connect = Some(temp_connect::TempConnect::with(start));
            }
            ui.add_space(24.0);
            ui.weak(tr("Doble clic en un equipo del árbol para conectar."));
            ui.weak(tr(
                "Clic derecho para editar, mover, duplicar o abrir SFTP.",
            ));
        });
    }

    fn active_tab_ui(&mut self, ui: &mut egui::Ui) {
        let mut open_sftp: Option<(Session, Option<SshHandle>)> = None;
        // Lo que se ha pedido sobre el navegador tunelizado del equipo de
        // esta pestaña (véase `browser_view`).
        let mut browser: Option<browser_view::BrowserRequest> = None;
        let mut edit_here: Option<String> = None;
        let mut reconnect = false;
        // «Teclear › La contraseña de este equipo».
        let mut wants_password = false;
        let mut recorded: Option<Vec<u8>> = None;
        let mut bar_request = None;
        // Terminales abiertos (para el menú de difusión) y cuántos reciben
        // ahora mismo lo que se escriba.
        let terminals: Vec<(u64, String, bool)> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, tab)| match &tab.kind {
                // Con el número de pestaña, para distinguir títulos iguales.
                TabKind::Terminal(t) => Some((
                    tab.id,
                    format!("{}. {}", i + 1, crate::mask::names(&tab.title)),
                    t.is_connected(),
                )),
                _ => None,
            })
            .collect();
        let mut mirrored: Vec<TermInput> = vec![];
        let mut notice: Option<(String, bool)> = None;
        let mut cancel_reconnect = false;
        let mut detach_tmux = false;
        let mut diagnose: Option<String> = None;
        // Lo que ha pedido una pestaña de comparar (véase `file_diff_view`).
        let mut diff_request: Option<file_diff_view::DiffRequest> = None;
        // Un enlace pulsado en las novedades.
        let mut news_link: Option<String> = None;
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        // Cada pestaña tiene su propio espacio de ids (foco, scroll…).
        let tab_id = tab.id;
        // Lo que va por encima del terminal o del escritorio.
        let above = ui.available_rect_before_wrap();
        let allow = old_algorithms_view::offer(tab, &self.tree).filter(|offer| offer.banner(ui));
        ui.push_id(tab_id, |ui| match &mut tab.kind {
            TabKind::Terminal(term) => {
                let header = ui.make_persistent_id("header");
                let state = |ui: &mut egui::Ui, term: &mut TerminalView| {
                    match &term.state {
                        ConnState::Connecting => {
                            ui.spinner();
                            ui.label(tr("Conectando…"));
                        }
                        ConnState::Connected => {
                            status_dot(ui, ok_color());
                            ui.colored_label(ok_color(), tr("Conectado"));
                        }
                        ConnState::Closed(_) => {
                            status_dot(ui, ui.visuals().error_fg_color);
                            ui.colored_label(ui.visuals().error_fg_color, tr("Desconectado"));
                            if let Some(r) = &tab.reconnect {
                                let max = self.settings.reconnect_attempts;
                                cancel_reconnect = countdown_ui(ui, r, max);
                            }
                            if tab.session.is_some() && ui.button(tr("⟳ Reconectar")).clicked() {
                                reconnect = true;
                            }
                            if let ConnState::Closed(Some(error)) = &term.state
                                && tab.session.is_some()
                                && diagnostics_view::diagnose_button(ui)
                            {
                                diagnose = Some(error.clone());
                            }
                        }
                    }
                    if let Some(s) = &tab.session {
                        // (Con el modo presentación, tapado: `crate::mask`.)
                        let target = crate::mask::target(&s.target()).into_owned();
                        let target = egui::Label::new(RichText::new(target).weak()).truncate();
                        chrome::header_name(ui, header, |ui| ui.add(target));
                        old_algorithms_view::terminal_badge(ui, term);
                        if notes_view::tab_button(ui, Some(s.id)) {
                            term.request_focus();
                        }
                        detach_tmux = tmux_view::header(ui, term, self.rt.handle(), &self.waker);
                        if s.protocol.is_ssh()
                            && term.state == ConnState::Connected
                            && ui
                                .button("📂 SFTP")
                                .on_hover_text(tr("Explorar ficheros sobre esta misma conexión"))
                                .clicked()
                        {
                            open_sftp = Some((s.clone(), term.ssh.clone()));
                        }
                        // El navegador tunelizado de este equipo: se abre
                        // desde aquí y, mientras esté abierto, se ve y se
                        // cierra desde aquí.
                        if s.protocol.is_ssh() {
                            browser = browser_view::header_button(ui, self.browsers.get(&s.id));
                        }
                        // «⬆ Elevar a root»: una shell de root en esta
                        // misma sesión (véase `crate::terminal::root`).
                        if s.protocol.is_ssh() && term.state == ConnState::Connected {
                            crate::terminal::root::header_button(ui, term);
                        }
                        if !term.tunnels.is_empty() {
                            let active = term
                                .tunnels
                                .iter()
                                .filter(|t| matches!(t, Some(TunnelStatus::Active)))
                                .count();
                            let all_ok = active == term.tunnels.len();
                            let color = if all_ok { ok_color() } else { warn_color() };
                            let details: Vec<String> = term
                                .tunnels_of(&s.tunnels)
                                .map(|(tunnel, status)| {
                                    let what = tunnel.describe();
                                    match status {
                                        Some(TunnelStatus::Active) => trf!("Activo: {what}", what),
                                        Some(TunnelStatus::Failed(e)) => {
                                            trf!("Error: {what}: {error}", what, error = e)
                                        }
                                        None => trf!("Pendiente: {what}", what),
                                    }
                                })
                                .collect();
                            ui.colored_label(
                                color,
                                trf!(
                                    "Túneles {active}/{total}",
                                    active,
                                    total = term.tunnels.len()
                                ),
                            )
                            .on_hover_text(crate::mask::names(&details.join("\n")));
                        }
                    }
                    if term.is_recording() {
                        status_dot(ui, ui.visuals().error_fg_color);
                        ui.label(tr("Grabando snippet"));
                        if ui.button(tr("⏹ Detener")).clicked() {
                            recorded = Some(term.stop_recording());
                        }
                    }
                    broadcast_button(ui, &mut self.broadcast, &terminals, tab_id);
                };
                let tools = |ui: &mut egui::Ui, term: &mut TerminalView| {
                    let now = ui.input(|i| i.time);
                    if ui
                        .small_button("A+")
                        .on_hover_text(tr("Letra más grande"))
                        .clicked()
                    {
                        term.zoom_by(1.0, now);
                    }
                    if ui
                        .small_button("A−")
                        .on_hover_text(tr("Letra más pequeña"))
                        .clicked()
                    {
                        term.zoom_by(-1.0, now);
                    }
                    // Con zoom, su porcentaje: pulsándolo se vuelve al
                    // tamaño del tema.
                    if term.font_delta != 0.0
                        && ui
                            .small_button(trf!("{pct} %", pct = term.zoom_percent()))
                            .on_hover_text(tr(
                                "Zoom de esta pestaña: pulsa para volver al 100 %. También \
                                     se cambia con Ctrl + rueda.",
                            ))
                            .clicked()
                    {
                        term.zoom_reset(now);
                    }
                    if ui
                        .small_button("🔍")
                        .on_hover_text(crate::keymap::current().with_shortcut(
                            tr("Buscar en el terminal y su historial"),
                            crate::keymap::Action::Search,
                        ))
                        .clicked()
                    {
                        term.open_search();
                    }
                    // Registro de la sesión en un fichero.
                    let (label, hover) = match &term.log {
                        Some(log) => (
                            RichText::new(tr("⏺ Registrando")).color(ui.visuals().error_fg_color),
                            trf!(
                                "Guardando lo que muestra este terminal en\n{ruta}\n\
                                     Pulsa para dejar de registrar.",
                                ruta = crate::mask::session_file(log.path())
                            ),
                        ),
                        None => (
                            RichText::new(tr("⏺ Registrar")),
                            tr("Guardar en un fichero de texto lo que muestre este terminal")
                                .to_string(),
                        ),
                    };
                    if ui.small_button(label).on_hover_text(hover).clicked() {
                        match term.log.take() {
                            Some(log) => {
                                notice = Some((
                                    trf!(
                                        "Registro guardado en {ruta}",
                                        ruta = crate::mask::session_file(log.path())
                                    ),
                                    false,
                                ));
                            }
                            None => {
                                let target =
                                    tab.session.as_ref().map(|s| s.target()).unwrap_or_default();
                                match crate::session_log::SessionLog::start(
                                    &self.settings.log.dir(),
                                    &tab.title,
                                    &target,
                                    self.settings.log.timestamps,
                                ) {
                                    Ok(log) => {
                                        notice = Some((
                                            trf!(
                                                "Registrando en {ruta}",
                                                ruta = crate::mask::session_file(log.path())
                                            ),
                                            false,
                                        ));
                                        term.log = Some(log);
                                    }
                                    Err(e) => notice = Some((format!("{e:#}"), true)),
                                }
                            }
                        }
                    }
                    if let Some(error) = term.log.as_mut().and_then(|l| l.error.take()) {
                        // Disco lleno, carpeta borrada…: se deja de registrar.
                        notice = Some((error, true));
                        term.log = None;
                    }
                    // Grabación de la sesión (.cast) e historial de órdenes.
                    term_tools::header_buttons(
                        ui,
                        term,
                        &tab.title,
                        &self.settings.log,
                        &mut notice,
                        &mut self.term_tools,
                    );
                };
                // (Si no caben en una fila, las herramientas bajan a otra.)
                chrome::two_sides(ui, header, &mut **term, state, tools);
                // Lo que se esté subiendo a este equipo por haberlo soltado
                // sobre la pestaña (véase `term_drop`).
                self.uploads.bar(ui, tab_id);
                // La barra de información del servidor ocupa una franja fija
                // bajo el terminal.
                let bar = tab
                    .session
                    .as_ref()
                    .filter(|s| wants_server_bar(&self.settings.server_bar, s));
                let area = ui.available_rect_before_wrap();
                let bar_height = match bar {
                    Some(_) => server_bar::height(ui).min(area.height() / 3.0),
                    None => 0.0,
                };
                let mut term_rect = area;
                term_rect.max.y -= bar_height;
                refocus::bar(ui, above.with_max_y(term_rect.top()), None);
                // Con la difusión activa, lo que se escriba aquí se anota para
                // repetirlo en los demás terminales del grupo.
                let receivers = terminals
                    .iter()
                    .filter(|(id, ..)| self.broadcast.includes(*id))
                    .count();
                let sending = self.broadcast.includes(tab_id) && receivers > 1;
                term.mirror = sending.then(Vec::new);
                // Sin diálogos abiertos, el teclado es del terminal.
                ui.scope_builder(egui::UiBuilder::new().max_rect(term_rect), |ui| term.ui(ui));
                // Ficheros soltados del explorador del sistema: se suben a
                // la carpeta en la que está el terminal (solo por SSH).
                if tab.session.as_ref().is_some_and(|s| s.protocol.is_ssh())
                    && term.state == ConnState::Connected
                    && let Some(handle) = term.ssh.clone()
                {
                    let target = match term.working_dir() {
                        Some(dir) => term_drop::Target::Dir(dir),
                        None => term_drop::Target::Unknown,
                    };
                    let (hovering, paths) = dropped_files(ui, term_rect);
                    if hovering {
                        term_drop::drop_hint(ui, term_rect, &target);
                    }
                    if !paths.is_empty() {
                        self.uploads.start(
                            tab_id,
                            &handle,
                            self.rt.handle(),
                            &self.prompter,
                            paths,
                            &target,
                        );
                    }
                }
                mirrored = term.mirror.take().unwrap_or_default();
                if sending {
                    // Un marco bien visible: escribir en varios servidores a
                    // la vez no debe pasar inadvertido.
                    ui.painter().rect_stroke(
                        term_rect,
                        0.0,
                        egui::Stroke::new(2.0, warn_color()),
                        egui::StrokeKind::Inside,
                    );
                }
                if let Some(session) = bar {
                    let mut bar_rect = area;
                    bar_rect.min.y = term_rect.max.y;
                    ui.scope_builder(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
                        if let Some(request) = server_bar::show(
                            ui,
                            &self.tree,
                            &self.settings.server_bar,
                            session,
                            term.monitor.as_ref(),
                        ) {
                            bar_request = Some((session.clone(), request));
                        }
                    });
                    refocus::bar(ui, bar_rect, None);
                }
            }
            TabKind::Sftp(view) => {
                view.ui(ui);
                edit_here = view.edit_here.take();
                diagnose = view.requests.diagnose.take();
            }
            TabKind::Editor(view) => view.ui(ui),
            TabKind::Follow(view) => {
                let palette = crate::theme::terminal_palette();
                view.ui(ui, &palette);
            }
            TabKind::Diff(view) => diff_request = view.ui(ui),
            TabKind::WhatsNew(view) => news_link = view.ui(ui),
            TabKind::Desktop(view) if tab.x_server => {
                ui.horizontal(|ui| {
                    status_dot(ui, ok_color());
                    ui.colored_label(ok_color(), tr("Servidor X integrado"));
                    let clients = self.xhost.running().map_or(0, |s| s.client_count());
                    ui.weak(match clients {
                        0 => tr("sin aplicaciones").to_string(),
                        1 => tr("1 aplicación").to_string(),
                        n => trf!("{n} aplicaciones", n),
                    });
                    if let Some((w, h)) = view.remote_size() {
                        ui.weak(format!("· {w}×{h}"));
                    }
                    if let Some(display) = self.xhost.local_display() {
                        ui.weak(tr("· programas locales:"));
                        if ui
                            .button(format!("DISPLAY={display}"))
                            .on_hover_text(tr("Copiar «export DISPLAY=…» al portapapeles"))
                            .clicked()
                        {
                            ui.ctx().copy_text(format!("export DISPLAY={display}"));
                            notice = Some((tr("Copiado al portapapeles").into(), false));
                        }
                    } else if let Some(error) = self.xhost.local_error() {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    if clients == 0 {
                        ui.weak(tr(
                            "· lanza una aplicación gráfica desde un terminal SSH con el \
                             reenvío X11 activado",
                        ));
                    }
                });
                refocus::bar(ui, above.with_max_y(ui.cursor().top()), None);
                if self.xhost.running().is_some_and(|s| s.rootless().is_some()) {
                    xwindows_view::placeholder(ui, self.x_windows.count());
                } else {
                    egui::Frame::NONE.show(ui, |ui| view.ui(ui));
                }
            }
            TabKind::Desktop(view) => {
                view.header(ui, |ui, view| {
                    match &view.state {
                        DesktopState::Connecting(_) => {
                            ui.spinner();
                            ui.label(tr("Conectando…"));
                        }
                        DesktopState::Connected => {
                            status_dot(ui, ok_color());
                            ui.colored_label(ok_color(), tr("Conectado"));
                        }
                        DesktopState::Closed(_) => {
                            status_dot(ui, ui.visuals().error_fg_color);
                            ui.colored_label(ui.visuals().error_fg_color, tr("Desconectado"));
                            if tab.session.is_some() && ui.button(tr("⟳ Reconectar")).clicked() {
                                reconnect = true;
                            }
                            if let DesktopState::Closed(Some(error)) = &view.state
                                && tab.session.is_some()
                                && diagnostics_view::diagnose_button(ui)
                            {
                                diagnose = Some(error.clone());
                            }
                        }
                    }
                    if let Some(s) = &tab.session {
                        view.host_label(ui).show(format!(
                            "{} · {}",
                            s.protocol.label(),
                            crate::mask::target(&s.target())
                        ));
                        if notes_view::tab_button(ui, Some(s.id)) {
                            view.request_focus();
                        }
                    }
                    if view.state == DesktopState::Connected {
                        old_algorithms_view::badge(ui, &view.algorithms);
                    }
                    if let Some((w, h)) = view.remote_size() {
                        view.size_label(ui, w, h);
                        // Ctrl+Alt+Supr, la tecla Windows, «Teclear» y la
                        // distribución.
                        wants_password = view.key_buttons(ui, || {
                            type_password::known_password(
                                tab.session.as_ref(),
                                self.vault.as_ref(),
                                || Vault::exists(&crate::paths::vault_file()),
                            )
                        });
                        // Ficheros por el portapapeles (RDP) y avisos.
                        view.header_extras(ui);
                    }
                });
                refocus::bar(ui, above.with_max_y(ui.cursor().top()), None);
                egui::Frame::NONE.show(ui, |ui| view.ui(ui));
            }
        });

        self.mirror_to_group(tab_id, &mirrored);
        if let Some(request) = diff_request {
            self.serve_diff_request(tab_id, request);
        }
        if let Some(url) = news_link {
            self.open_whats_new_link(&url);
        }
        if let Some((message, is_error)) = notice {
            self.notify(message, is_error);
        }
        if wants_password {
            self.type_password(tab_id);
        }
        if let Some(error) = diagnose {
            self.diagnose_active_tab(error);
        }
        if let Some(offer) = allow {
            self.allow_old_algorithms(tab_id, offer);
        }

        if reconnect && let Some(session) = self.tabs[self.active].session.clone() {
            if matches!(self.tabs[self.active].kind, TabKind::Desktop(_)) {
                match self.new_desktop(&session) {
                    Ok(view) => self.tabs[self.active].kind = TabKind::Desktop(Box::new(view)),
                    Err(e) => self.notify(e, true),
                }
            } else {
                let active = self.active;
                match self.restart_terminal(active, tr("[Reconectando…]")) {
                    Ok(()) => {
                        self.tabs[active].reconnect = None;
                        self.focus_active_terminal();
                    }
                    Err(e) => self.notify(e, true),
                }
            }
        }
        if cancel_reconnect && let Some(tab) = self.tabs.get_mut(self.active) {
            // Se deja como un intento agotado: no vuelve a programarse.
            tab.reconnect = Some(Reconnect::spent());
        }
        if let Some((session, handle)) = open_sftp {
            self.open_sftp_for_terminal(session, handle, tab_id);
        }
        match browser {
            Some(browser_view::BrowserRequest::Open) => {
                if let Some(index) = self.tabs.iter().position(|t| t.id == tab_id) {
                    self.open_browser_from_tab(index);
                }
            }
            Some(browser_view::BrowserRequest::Stop) => {
                if let Some(id) = self
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .and_then(|t| t.session.as_ref())
                    .map(|s| s.id)
                {
                    self.stop_browser(id);
                }
            }
            None => {}
        }
        if let Some(path) = edit_here {
            self.open_remote_editor(tab_id, path);
        }
        if let Some(bytes) = recorded {
            self.finish_recording(bytes);
        }
        if let Some((session, request)) = bar_request {
            self.server_bar_request(&session, request);
        }
        // Soltar la sesión de tmux: se cierra la pestaña sin preguntar (la
        // sesión sigue viva en el servidor).
        if detach_tmux && let Some(index) = self.tabs.iter().position(|t| t.id == tab_id) {
            self.close_tab(index);
            self.notify(tr("Sesión de tmux soltada: sigue en el servidor"), false);
        }
    }

    fn finish_recording(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            self.notify(
                tr("No se tecleó nada: no se ha guardado ningún snippet"),
                true,
            );
        } else {
            self.recorded_macro = Some(RecordedMacro {
                name: String::new(),
                bytes,
                focused: false,
            });
        }
    }

    // ------------------------------------------------------------------
    // Diálogos
    // ------------------------------------------------------------------

    fn vault_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.vault_dialog else {
            return;
        };
        let id = egui::Id::unique("vault_dialog");
        if !modal::turn(ctx, id) {
            return;
        }
        let path = crate::paths::vault_file();
        let mut close = false;
        let mut stop = false;
        let mut opened: Option<Vault> = None;
        let mut changed = false;
        egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(400.0);
            let enter = modal::pressed(ui, egui::Key::Enter);
            match dialog {
                VaultDialog::Unlock {
                    password,
                    error,
                    focus,
                } => {
                    ui.heading(tr("🔐 Desbloquear baúl"));
                    ui.label(tr(
                        "Introduce la contraseña maestra para usar las credenciales guardadas.",
                    ));
                    let resp = ui.add(
                        egui::TextEdit::singleline(password)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                    // El foco se pide una sola vez (y tras cada intento fallido).
                    if *focus {
                        resp.request_focus();
                        *focus = false;
                    }
                    if let Some(e) = error {
                        ui.colored_label(ui.visuals().error_fg_color, e.as_str());
                    }
                    // Con el sistema (si está activado): en qué está; y si
                    // no, la casilla para activarlo.
                    self.os_unlock
                        .unlock_dialog_ui(ui, self.settings.vault_os_unlock);
                    self.os_unlock.offer_ui(ui, self.settings.vault_os_unlock);
                    ui.horizontal(|ui| {
                        if ui.button(tr("Desbloquear")).clicked() || enter {
                            match Vault::unlock(&path, password) {
                                Ok(v) => {
                                    self.os_unlock
                                        .typed(self.settings.vault_os_unlock, password);
                                    opened = Some(v)
                                }
                                Err(e) => {
                                    *error = Some(format!("{e:#}"));
                                    password.clear();
                                    *focus = true;
                                }
                            }
                        }
                        if ui.button(tr("Continuar sin baúl")).clicked() {
                            close = true;
                        }
                    });
                }
                VaultDialog::Create {
                    password,
                    confirm,
                    error,
                } => {
                    ui.heading(tr("🔐 Crear baúl de credenciales"));
                    ui.label(tr(
                        "Elige una contraseña maestra. Con ella se cifran las contraseñas y \
                         passphrases guardadas (Argon2id + XChaCha20-Poly1305).",
                    ));
                    ui.colored_label(
                        warn_color(),
                        tr("Si la olvidas, los secretos guardados no se pueden recuperar."),
                    );
                    ui.add(
                        egui::TextEdit::singleline(password)
                            .password(true)
                            .hint_text(tr("contraseña maestra"))
                            .desired_width(f32::INFINITY),
                    );
                    ui.add(
                        egui::TextEdit::singleline(confirm)
                            .password(true)
                            .hint_text(tr("repetir"))
                            .desired_width(f32::INFINITY),
                    );
                    if let Some(e) = error {
                        ui.colored_label(ui.visuals().error_fg_color, e.as_str());
                    }
                    self.os_unlock.offer_ui(ui, self.settings.vault_os_unlock);
                    ui.horizontal(|ui| {
                        if ui.button(tr("Crear baúl")).clicked() || enter {
                            if password.is_empty() {
                                *error = Some(tr("La contraseña no puede estar vacía").into());
                            } else if password != confirm {
                                *error = Some(tr("Las contraseñas no coinciden").into());
                            } else {
                                match Vault::create(&path, password) {
                                    Ok(v) => {
                                        self.os_unlock
                                            .created(self.settings.vault_os_unlock, password);
                                        opened = Some(v)
                                    }
                                    Err(e) => *error = Some(format!("{e:#}")),
                                }
                            }
                        }
                        if ui.button(tr("Ahora no")).clicked() {
                            close = true;
                        }
                    });
                }
                VaultDialog::Change {
                    password,
                    confirm,
                    error,
                } => {
                    ui.heading(tr("Cambiar contraseña maestra"));
                    ui.add(
                        egui::TextEdit::singleline(password)
                            .password(true)
                            .hint_text(tr("nueva contraseña maestra"))
                            .desired_width(f32::INFINITY),
                    );
                    ui.add(
                        egui::TextEdit::singleline(confirm)
                            .password(true)
                            .hint_text(tr("repetir"))
                            .desired_width(f32::INFINITY),
                    );
                    if let Some(e) = error {
                        ui.colored_label(ui.visuals().error_fg_color, e.as_str());
                    }
                    ui.horizontal(|ui| {
                        if ui.button(tr("Cambiar")).clicked() || enter {
                            if password.is_empty() {
                                *error = Some(tr("La contraseña no puede estar vacía").into());
                            } else if password != confirm {
                                *error = Some(tr("Las contraseñas no coinciden").into());
                            } else {
                                match self.vault.as_mut().map(|v| v.change_master(password)) {
                                    Some(Ok(())) => {
                                        // Y lo guardado en el sistema, si lo hay.
                                        self.os_unlock.master_changed(
                                            self.settings.vault_os_unlock,
                                            password,
                                        );
                                        changed = true
                                    }
                                    Some(Err(e)) => *error = Some(format!("{e:#}")),
                                    None => *error = Some(tr("El baúl está bloqueado").into()),
                                }
                            }
                        }
                        if ui.button(tr("Cancelar")).clicked() {
                            close = true;
                        }
                    });
                }
            }
            stop = self.connect_all.prompt_row(ui);
        });
        if let Some(v) = opened {
            self.vault = Some(v);
            self.vault_dialog = None;
            self.notify(tr("Baúl desbloqueado"), false);
        } else if changed {
            self.vault_dialog = None;
            self.notify(tr("Contraseña maestra cambiada"), false);
        } else if close || stop {
            self.vault_dialog = None;
        }
        if stop {
            self.stop_connect_all();
        }
    }

    fn prompt_ui(&mut self, ctx: &egui::Context) {
        self.prompts.skip_abandoned();
        let id = self.prompts.window();
        if let Some(ActivePrompt::ChangedKey(question)) = self.prompts.waiting.front_mut() {
            let mut stop = false;
            let below = |ui: &mut egui::Ui| stop = self.connect_all.prompt_row(ui);
            if let Some(accepted) = question.show(ctx, id, below) {
                self.prompts.next();
                if let Some(change) = accepted {
                    for prompt in &mut self.prompts.waiting {
                        prompt.answer_changed_key(&change);
                    }
                }
                self.refocus_after_question(ctx);
            }
            if stop {
                self.stop_connect_all();
            }
            return;
        }
        let vault_open = self.vault.is_some();
        let Some(prompt) = self.prompts.waiting.front_mut() else {
            return;
        };
        if !modal::turn(ctx, id) {
            return;
        }
        let mut done = false;
        let mut stop = false;
        // Lo que se ha dicho de una clave desconocida.
        let mut trusted = None;
        egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(460.0);
            let enter = modal::pressed(ui, egui::Key::Enter);
            let escape = modal::pressed(ui, egui::Key::Escape);
            match prompt {
                ActivePrompt::HostKey {
                    host,
                    port,
                    algorithm,
                    fingerprint,
                    reply,
                } => {
                    ui.heading(tr("Host desconocido"));
                    ui.label(trf!(
                        "No se puede verificar la autenticidad de {host}:{port}. \
                    Es la primera vez que te conectas a este servidor.",
                        host = crate::mask::host(host),
                        port
                    ));
                    ui.add_space(4.0);
                    // (La marca «certificado TLS» llega siempre sin traducir;
                    // tras un salto de línea puede venir por qué no se confía.)
                    let is_certificate = algorithm.starts_with("certificado");
                    if let Some((_, reason)) = algorithm.split_once('\n') {
                        let reason = crate::mask::foreign(reason);
                        ui.colored_label(crate::theme::warn_color(), reason);
                    }
                    if is_certificate {
                        ui.label(tr("Huella del certificado TLS:"));
                    } else {
                        ui.label(trf!("Huella de la clave {algorithm}:", algorithm));
                    }
                    ui.label(RichText::new(fingerprint.as_str()).monospace().strong());
                    ui.add_space(4.0);
                    ui.weak(if is_certificate {
                        tr(
                            "Comprueba la huella con el administrador del servidor. Si confías, \
                             se recordará y se avisará si cambia.",
                        )
                    } else {
                        tr(
                            "Comprueba la huella con el administrador del servidor. Si confías, \
                             se guardará en known_hosts y se avisará si cambia.",
                        )
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button(tr("Confiar y conectar")).clicked() {
                            if let Some(r) = reply.take() {
                                let _ = r.send(true);
                            }
                            done = true;
                            trusted = Some(true);
                        }
                        if ui.button(tr("Cancelar")).clicked() || escape {
                            if let Some(r) = reply.take() {
                                let _ = r.send(false);
                            }
                            done = true;
                            trusted = Some(false);
                        }
                    });
                }
                // (Tiene su propia ventana: véase arriba.)
                ActivePrompt::ChangedKey(_) => {}
                ActivePrompt::Secret {
                    title,
                    message,
                    echo,
                    allow_save,
                    value,
                    save,
                    focused,
                    reply,
                } => {
                    // (Lo que dice puede venir del servidor, que nombra a
                    // quien quiere.)
                    ui.heading(crate::mask::foreign(title));
                    ui.label(crate::mask::foreign(message));
                    let resp = ui.add(
                        egui::TextEdit::singleline(value)
                            .password(!*echo)
                            .desired_width(f32::INFINITY),
                    );
                    if !*focused {
                        resp.request_focus();
                        *focused = true;
                    }
                    if *allow_save {
                        if vault_open {
                            ui.checkbox(save, tr("Guardar en el baúl cifrado"));
                        } else {
                            ui.weak(tr("Baúl bloqueado: no se guardará."));
                        }
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button(tr("Aceptar")).clicked() || enter {
                            if let Some(r) = reply.take() {
                                let _ = r.send(Some(SecretAnswer {
                                    value: std::mem::take(value),
                                    save: *save && *allow_save && vault_open,
                                }));
                            }
                            done = true;
                        }
                        if ui.button(tr("Cancelar")).clicked() || escape {
                            if let Some(r) = reply.take() {
                                let _ = r.send(None);
                            }
                            done = true;
                        }
                    });
                }
            }
            stop = self.connect_all.prompt_row(ui);
        });
        if done {
            let answered = self.prompts.next();
            if let (Some(answered), Some(trusted)) = (answered, trusted) {
                for prompt in &mut self.prompts.waiting {
                    prompt.answer_alike(&answered, trusted);
                }
            }
            self.refocus_after_question(ctx);
        }
        if stop {
            self.stop_connect_all();
        }
    }

    /// Editor de una sesión nueva en la carpeta indicada. Si la carpeta
    /// define la autenticación o los saltos, la sesión nace heredándolos.
    fn new_session(&self, parent: Option<Uuid>) -> SessionEditor {
        let mut editor = SessionEditor::new(parent);
        let inherited = self.tree.inherited(parent);
        editor.session.inherit_auth = inherited.auth.is_some();
        editor.session.inherit_jumps = inherited.jumps.is_some();
        editor
    }

    fn confirm_delete_ui(&mut self, ctx: &egui::Context) {
        let Some(id) = self.confirm_delete else {
            return;
        };
        let Some(node) = self.tree.find(id) else {
            self.confirm_delete = None;
            return;
        };
        let name = crate::mask::names(&node.name()).into_owned();
        let session_ids = Tree::session_ids(node);
        let is_folder = matches!(node, Node::Folder(_));
        let mut close = false;
        let mut delete = false;
        egui::Modal::new(egui::Id::unique("confirm_delete")).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(400.0);
            ui.heading(tr("Eliminar"));
            if is_folder {
                ui.label(trf!(
                    "Se eliminará la carpeta «{name}» con las {n} sesión(es) que contiene \
                     y sus credenciales guardadas.",
                    name,
                    n = session_ids.len()
                ));
            } else {
                ui.label(trf!(
                    "Se eliminará la sesión «{name}» y sus credenciales guardadas.",
                    name
                ));
            }
            ui.weak(tr("Esta acción no se puede deshacer."));
            ui.horizontal(|ui| {
                if ui
                    .button(RichText::new(tr("Eliminar")).color(ui.visuals().error_fg_color))
                    .clicked()
                {
                    delete = true;
                }
                if ui.button(tr("Cancelar")).clicked() || modal::pressed(ui, egui::Key::Escape) {
                    close = true;
                }
            });
        });
        if delete {
            self.tree.remove(id);
            self.forget_recents(&session_ids);
            if let Some(vault) = &mut self.vault {
                for sid in session_ids {
                    let _ = vault.remove_prefix(&format!("{sid}/"));
                }
            }
            self.save_tree();
            self.confirm_delete = None;
            if self.selected == Some(id) {
                self.selected = None;
            }
        } else if close {
            self.confirm_delete = None;
        }
    }

    fn rdp_prompt_ui(&mut self, ctx: &egui::Context) {
        let vault_open = self.vault.is_some();
        let Some(prompt) = &mut self.rdp_prompt else {
            return;
        };
        let id = egui::Id::unique("rdp_prompt");
        if !modal::turn(ctx, id) {
            return;
        }
        let mut close = false;
        let mut launch = false;
        let mut stop = false;
        egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(400.0);
            ui.heading(tr("Escritorio remoto"));
            ui.label(trf!(
                "Contraseña de {user} en {host}",
                user = if prompt.session.username.is_empty() {
                    tr("(usuario)").into()
                } else {
                    crate::mask::user(&prompt.session.username)
                },
                host = crate::mask::host(&prompt.session.host)
            ));
            let resp = ui.add(
                egui::TextEdit::singleline(&mut prompt.password)
                    .password(true)
                    .desired_width(f32::INFINITY),
            );
            if !prompt.focused {
                resp.request_focus();
                prompt.focused = true;
            }
            prompt.save_row(ui, vault_open);
            ui.weak(trf!(
                "Cliente: {client}",
                client = crate::rdp::client_description()
            ));
            let enter = modal::pressed(ui, egui::Key::Enter);
            let valid = !prompt.password.is_empty();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(valid, egui::Button::new(tr("Conectar")))
                    .clicked()
                    || (enter && valid)
                {
                    launch = true;
                }
                if ui.button(tr("Cancelar")).clicked() || modal::pressed(ui, egui::Key::Escape) {
                    close = true;
                }
            });
            stop = self.connect_all.prompt_row(ui);
        });
        if stop {
            self.stop_connect_all();
        } else if launch {
            if let Some(prompt) = self.rdp_prompt.take() {
                // Solo se guarda si la sesión pertenece al árbol.
                if prompt.save
                    && vault_open
                    && prompt.session.can_save_secrets()
                    && self.tree.session(prompt.session.id).is_some()
                {
                    self.store_secrets(vec![(
                        prompt.session.password_key(),
                        prompt.password.clone(),
                    )]);
                }
                self.launch_rdp(&prompt.session, Some(&prompt.password));
            }
        } else if close {
            self.rdp_prompt = None;
        }
    }
}

/// Resume la salida de FreeRDP: las primeras líneas de error, sin prefijos.
fn rdp_error_summary(log: &str) -> String {
    let mut out: Vec<&str> = vec![];
    for line in log.lines().filter(|l| l.contains("[ERROR]")) {
        // Formato: "[hora] [pid] [ERROR][módulo] - [función]: mensaje"
        let msg = line.rsplit_once("]: ").map_or(line, |(_, m)| m).trim();
        if !msg.is_empty() && !out.contains(&msg) {
            out.push(msg);
        }
        if out.len() == 2 {
            break;
        }
    }
    out.join(" · ")
}

/// Icono de una pestaña y color de su punto de estado (conectando,
/// conectada, cerrada…).
fn tab_badge(tab: &Tab, visuals: &egui::Visuals) -> (&'static str, Color32) {
    match &tab.kind {
        TabKind::Terminal(t) => (
            tab.session.as_ref().map_or("💻", |s| s.protocol.icon()),
            match t.state {
                ConnState::Connecting => warn_color(),
                ConnState::Connected => ok_color(),
                ConnState::Closed(_) => visuals.error_fg_color,
            },
        ),
        TabKind::Sftp(s) => (
            // (El explorador de un equipo FTP lleva el icono de FTP.)
            tab.session
                .as_ref()
                .filter(|s| s.protocol == Protocol::Ftp)
                .map_or("📂", |s| s.protocol.icon()),
            match s.state {
                SftpState::Connecting(_) => warn_color(),
                SftpState::Ready => ok_color(),
                SftpState::Closed(_) => visuals.error_fg_color,
            },
        ),
        TabKind::Desktop(d) => (
            tab.session.as_ref().map_or("🖥", |s| s.protocol.icon()),
            match d.state {
                DesktopState::Connecting(_) => warn_color(),
                DesktopState::Connected => ok_color(),
                DesktopState::Closed(_) => visuals.error_fg_color,
            },
        ),
        TabKind::Editor(e) => (e.tab_icon(), e.tab_color(visuals)),
        TabKind::Follow(f) => (f.tab_icon(), f.tab_color(visuals)),
        TabKind::Diff(d) => (d.tab_icon(), d.tab_color(visuals)),
        TabKind::WhatsNew(n) => (n.tab_icon(), n.tab_color(visuals)),
    }
}

/// Punto de estado (verde / ámbar / rojo).
fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

fn move_menu(
    ui: &mut egui::Ui,
    id: Uuid,
    folders: &[(Uuid, String)],
    actions: &mut Vec<TreeAction>,
) {
    ui.menu_button(tr("Mover a"), |ui| {
        if ui.button(tr("(raíz)")).clicked() {
            actions.push(TreeAction::Move(id, None));
            ui.close();
        }
        for (fid, path) in folders {
            if *fid != id && ui.button(crate::mask::names(path).into_owned()).clicked() {
                actions.push(TreeAction::Move(id, Some(*fid)));
                ui.close();
            }
        }
    });
}

/// Lo que se arrastra desde el explorador del sistema sobre `rect`: si hay
/// algo encima (para indicar dónde va a caer) y las rutas de lo que se
/// acaba de soltar.
fn dropped_files(ui: &egui::Ui, rect: egui::Rect) -> (bool, Vec<std::path::PathBuf>) {
    let (hovering, dropped) = ui.input(|i| {
        let over = |pos: Option<egui::Pos2>| pos.is_none_or(|pos| rect.contains(pos));
        (
            !i.raw.hovered_files.is_empty() && over(i.pointer.latest_pos()),
            i.raw.dropped_files.clone(),
        )
    });
    if !hovering && dropped.is_empty() {
        return (false, vec![]);
    }
    // Con una ventana o un diálogo encima, lo que se suelta es para ellos.
    if term_drop::covered(ui.ctx()) {
        return (false, vec![]);
    }
    let paths = dropped
        .iter()
        .map(|file| file.path().to_path_buf())
        .filter(|path| !path.as_os_str().is_empty())
        .collect();
    (hovering, paths)
}

fn session_row(
    ui: &mut egui::Ui,
    s: &Session,
    selected: Option<Uuid>,
    folders: &[(Uuid, String)],
    actions: &mut Vec<TreeAction>,
) {
    session_row_in(ui, s, selected, folders, actions, false, None);
}

/// Fila de un equipo que ha salido en una búsqueda (`found`): si es solo por
/// sus notas, lo dice.
fn found_row(
    ui: &mut egui::Ui,
    s: &Session,
    selected: Option<Uuid>,
    folders: &[(Uuid, String)],
    actions: &mut Vec<TreeAction>,
    found: &crate::tags::Found,
) {
    let in_notes = found.only_in_notes(s.id);
    session_row_in(ui, s, selected, folders, actions, in_notes, None);
}

/// Fila de un equipo; con `dnd` (en el árbol), se puede arrastrar.
/// `in_notes`: ha salido en una búsqueda solo por sus notas.
fn session_row_in(
    ui: &mut egui::Ui,
    s: &Session,
    selected: Option<Uuid>,
    folders: &[(Uuid, String)],
    actions: &mut Vec<TreeAction>,
    in_notes: bool,
    dnd: Option<&mut tree_look_view::Dnd>,
) {
    // (El icono, el color y las marcas los pone la fila.)
    // Con el modo presentación, el nombre, el usuario y la dirección salen
    // tapados (véase `crate::mask`).
    let label = format!(
        "{}{}",
        crate::mask::names(&s.display_name()),
        tags_view::star(s)
    );
    // (Tenue si es de una máquina parada, según su inventario.)
    let label = inventory_view::row_label(ui, s.id, label);
    let hover = format!(
        "{} · {}{}:{}{}{}{}",
        s.protocol.label(),
        if s.username.is_empty() {
            String::new()
        } else {
            format!("{}@", crate::mask::user(&s.username))
        },
        crate::mask::host(&s.host),
        s.port,
        if s.protocol.is_ssh() && s.auth != AuthMethod::Password {
            format!(" · {}", s.auth.label())
        } else {
            String::new()
        },
        tags_view::hover_tags(ui, s.id),
        inventory_view::hover_state(ui, s.id)
    );
    let selected = selected == Some(s.id);
    let resp = tree_look_view::host_row(ui, s, selected, label, hover, in_notes, dnd);
    if resp.double_clicked() {
        actions.push(TreeAction::Connect(s.id));
    } else if resp.clicked() {
        actions.push(TreeAction::Select(s.id));
    }
    resp.context_menu(|ui| {
        // Los de una carpeta de inventario no se editan, mueven ni borran.
        if inventory_view::session_menu(ui, s, actions) {
            return;
        }
        if ui.button(tr("Conectar")).clicked() {
            actions.push(TreeAction::Connect(s.id));
            ui.close();
        }
        match s.protocol {
            Protocol::Ssh => {
                if ui.button(tr("📂 Abrir SFTP")).clicked() {
                    actions.push(TreeAction::OpenAs(s.id, Protocol::Sftp));
                    ui.close();
                }
                if ui
                    .button(tr("🌐 Navegador"))
                    .on_hover_text(tr(
                        "Abre el navegador de esta máquina con todo su tráfico por este \
                         servidor: en él, localhost es el del servidor",
                    ))
                    .clicked()
                {
                    actions.push(TreeAction::Browser(s.id));
                    ui.close();
                }
                if ui
                    .button(tr("🐳 Contenedores…"))
                    .on_hover_text(tr(
                        "Docker, Podman y Kubernetes de este equipo: shell, registro, arrancar y \
                         parar",
                    ))
                    .clicked()
                {
                    actions.push(TreeAction::Containers(s.id));
                    ui.close();
                }
            }
            Protocol::Sftp => {
                if ui.button(tr("💻 Abrir terminal SSH")).clicked() {
                    actions.push(TreeAction::OpenAs(s.id, Protocol::Ssh));
                    ui.close();
                }
            }
            Protocol::Rdp => {
                let (label, embedded) = if s.rdp.embedded {
                    (tr("🖥 Abrir con el cliente externo"), false)
                } else {
                    (tr("🖥 Abrir integrado en una pestaña"), true)
                };
                if ui.button(label).clicked() {
                    actions.push(TreeAction::OpenRdp(s.id, embedded));
                    ui.close();
                }
            }
            Protocol::Vnc | Protocol::Telnet | Protocol::Serial | Protocol::Ftp => {}
        }
        diagnostics_view::menu_entry(ui, s, actions);
        wol_view::menu_entry(ui, s, actions);
        ui.separator();
        notes_view::menu_entry(ui, s, actions);
        if ui.button(tr("✏ Editar…")).clicked() {
            actions.push(TreeAction::Edit(s.id));
            ui.close();
        }
        if ui.button(tr("Duplicar")).clicked() {
            actions.push(TreeAction::Duplicate(s.id));
            ui.close();
        }
        hosts_bulk::copy_entry(ui, s, actions);
        tags_view::favorite_entry(ui, s, actions);
        tree_look_view::color_menu(ui, s.id, s.color, actions);
        move_menu(ui, s.id, folders, actions);
        ui.separator();
        if ui.button(tr("🗑 Eliminar…")).clicked() {
            actions.push(TreeAction::Delete(s.id));
            ui.close();
        }
    });
}

fn tree_ui(
    ui: &mut egui::Ui,
    nodes: &[Node],
    selected: Option<Uuid>,
    folders: &[(Uuid, String)],
    actions: &mut Vec<TreeAction>,
    dnd: &mut tree_look_view::Dnd,
) {
    for node in nodes {
        match node {
            Node::Folder(f) => {
                // (Con el modo presentación, el nombre sale tapado.)
                let label = crate::mask::names(&inventory_view::folder_label(ui, f)).into_owned();
                let title = if selected == Some(f.id) {
                    RichText::new(label).strong()
                } else {
                    RichText::new(label)
                };
                // (Plegable, con su color; se arrastra y recibe lo que se suelta.)
                let header = tree_look_view::folder(ui, f, title, dnd, |ui, dnd| {
                    inventory_view::folder_status(ui, f, actions);
                    if f.children.is_empty() {
                        let empty = ui.weak(tr("(vacía)"));
                        dnd.empty(&empty, f.id);
                    }
                    tree_ui(ui, &f.children, selected, folders, actions, dnd);
                });
                if header.clicked() {
                    actions.push(TreeAction::Select(f.id));
                }
                tags_view::folder_hover(&header, f);
                inventory_view::folder_hover(&header, f);
                header.context_menu(|ui| {
                    // Las de inventario (y lo que generan) llevan el suyo.
                    if inventory_view::folder_menu(ui, f, folders, actions) {
                        return;
                    }
                    if ui.button(tr("➕ Nueva sesión aquí")).clicked() {
                        actions.push(TreeAction::NewSession(Some(f.id)));
                        ui.close();
                    }
                    hosts_bulk::menu_entry(ui, Some(f.id), actions);
                    if ui.button(tr("📁 Nueva subcarpeta")).clicked() {
                        actions.push(TreeAction::NewFolder(Some(f.id)));
                        ui.close();
                    }
                    inventory_view::new_entry(ui, Some(f.id), actions);
                    ui.separator();
                    if ui.button(tr("✏ Editar carpeta…")).clicked() {
                        actions.push(TreeAction::RenameFolder(f.id));
                        ui.close();
                    }
                    tree_look_view::color_menu(ui, f.id, f.defaults.color, actions);
                    connect_all_view::folder_entry(ui, f, actions);
                    if ui
                        .button(tr("▶ Ejecutar una orden en sus equipos…"))
                        .on_hover_text(tr(
                            "Lanza la misma orden en todos sus equipos SSH y recoge lo que \
                             contesta cada uno",
                        ))
                        .clicked()
                    {
                        actions.push(TreeAction::RunOnFolder(f.id));
                        ui.close();
                    }
                    if ui
                        .button(tr("📊 Panel de estado"))
                        .on_hover_text(tr(
                            "Vigila a la vez todos sus equipos SSH: conexión, CPU, memoria, \
                             disco y alertas",
                        ))
                        .clicked()
                    {
                        actions.push(TreeAction::Dashboard(f.id));
                        ui.close();
                    }
                    move_menu(ui, f.id, folders, actions);
                    ui.separator();
                    if ui.button(tr("🗑 Eliminar…")).clicked() {
                        actions.push(TreeAction::Delete(f.id));
                        ui.close();
                    }
                });
            }
            Node::Session(s) => {
                session_row_in(ui, s, selected, folders, actions, false, Some(dnd));
            }
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // También con la ventana minimizada u oculta, que no se pinta.
        self.main_window_tick(ctx, frame);
        // (A la vista, de cerrarla se encarga `ui`.)
        if self.unpainted(ctx) {
            self.hold_quit(ctx);
        }
        self.connections_tick(ctx);
        self.sync_tick(ctx);
        self.share_tick(ctx);
        self.launch_poll(ctx);
        self.inventory_tick(ctx);
        self.update_sync();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_settings();
        // En macOS, «Salir de GodRemote» (⌘Q) no pasa por `quit_guard`: los
        // navegadores siguen abiertos, y los de las conexiones temporales,
        // con su perfil en el disco. (Si se pasó, ya no queda ninguno.) Va
        // antes que lo de abajo, que puede abrir ya la versión nueva.
        self.discard_temporary_browsers();
        self.browsers.clear();
        self.main_window.let_go();
        self.update_leave();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.painted(ui.ctx());
        // Las pestañas sueltas (véase `detach`).
        self.detach_begin(ui.ctx());
        // Los atajos de los snippets se miran antes de que el terminal vea
        // las teclas.
        crate::keymap::set_option_key(self.settings.option_key);
        crate::keymap::begin_frame(ui.ctx(), &self.settings.keyboard);
        self.typing_tick(ui.ctx());
        self.dispatch_shortcuts(ui.ctx());
        self.sync_connecting();
        self.sync_theme(ui.ctx());
        self.sync_language();
        // El modo presentación, igual; con él puesto se apuntan los nombres
        // que hay que tapar (véase `crate::mask`), una vez cada uno.
        crate::mask::set(self.settings.presentation);
        crate::mask::learn_tree(&self.tree);
        for session in self.tabs.iter().filter_map(|tab| tab.session.as_ref()) {
            crate::mask::learn_session(session);
        }
        self.learn_other_names(ui.ctx());
        if let Some(probe) = &mut self.probe {
            probe.tick(ui.ctx());
        }

        // --- Eventos de fondo ---------------------------------------------
        while let Ok(req) = self.prompt_rx.try_recv() {
            self.prompts.waiting.push_back(match req {
                PromptRequest::HostKey {
                    host,
                    port,
                    algorithm,
                    fingerprint,
                    reply,
                } => ActivePrompt::HostKey {
                    host,
                    port,
                    algorithm,
                    fingerprint,
                    reply: Some(reply),
                },
                PromptRequest::ChangedKey { change, reply } => {
                    ActivePrompt::ChangedKey(changed_key_view::Question::new(change, reply))
                }
                PromptRequest::Secret {
                    title,
                    message,
                    echo,
                    allow_save,
                    reply,
                } => ActivePrompt::Secret {
                    title,
                    message,
                    echo,
                    allow_save,
                    value: String::new(),
                    save: allow_save && self.vault.is_some(),
                    focused: false,
                    reply: Some(reply),
                },
            });
        }
        // (Con el diálogo del baúl delante no se verían.)
        if self.vault_dialog.is_none() {
            for text in damaged::take_news(&crate::paths::data_dir()) {
                self.notify(text, true);
            }
            if self.main_window.news_of_another() {
                self.notify(
                    tr(
                        "Ya hay otro GodRemote abierto: lo que cambies en los dos a la vez se \
                         puede perder, porque queda lo que guarde el último",
                    ),
                    false,
                );
            }
        }
        while let Ok((msg, is_error)) = self.notice_rx.try_recv() {
            self.notify(msg, is_error);
        }
        // Las pestañas en segundo plano también procesan sus eventos.
        let mut secrets = vec![];
        // Pestaña cuyo sudo pide la contraseña para elevar a root.
        let mut ask_root = None;
        let mut notices = vec![];
        let mut infos = vec![];
        for tab in &mut self.tabs {
            match &mut tab.kind {
                TabKind::Terminal(t) => {
                    t.poll();
                    secrets.append(&mut t.secrets_to_save);
                    notices.append(&mut t.notices);
                    // Lo que el servidor (o el usuario) manda copiar.
                    if let Some(text) = t.take_clipboard() {
                        ui.ctx().copy_text(text);
                    }
                    infos.append(&mut t.take_infos());
                    if t.is_waiting_login() || t.is_elevating() {
                        ui.ctx().request_repaint_after(Duration::from_millis(120));
                    }
                    // «⬆ Elevar a root»: sudo pide la contraseña.
                    if t.root_needs_password() {
                        ask_root = Some(tab.id);
                    }
                    // Consulta del estado del servidor para la barra, con la
                    // configuración de ese equipo (la suya, la de su carpeta
                    // o la general).
                    let general = &self.settings.server_bar;
                    let bar = tab
                        .session
                        .as_ref()
                        .filter(|s| wants_server_bar(general, s))
                        .map(|s| crate::monitor::hosts::for_session(&self.tree, general, s).0);
                    match (&t.ssh, bar) {
                        (Some(handle), Some(bar)) => {
                            if t.monitor.as_ref().is_none_or(|m| m.is_stale(bar)) {
                                let mut monitor = crate::monitor::spawn(
                                    self.rt.handle(),
                                    handle.clone(),
                                    bar,
                                    self.waker.clone(),
                                );
                                // Mientras llega la primera muestra se
                                // conserva la última conocida.
                                monitor.stats = t.monitor.take().and_then(|m| m.stats);
                                t.monitor = Some(monitor);
                            }
                        }
                        _ => t.monitor = None,
                    }
                    if let Some(monitor) = &mut t.monitor {
                        monitor.poll();
                    }
                }
                TabKind::Sftp(s) => {
                    s.poll();
                    secrets.append(&mut s.secrets_to_save);
                }
                TabKind::Desktop(d) => {
                    d.poll();
                    secrets.append(&mut d.secrets_to_save);
                }
                TabKind::Editor(e) => {
                    e.poll();
                    secrets.append(&mut e.secrets_to_save);
                }
                TabKind::Follow(f) => {
                    f.poll(self.settings.follow_lines);
                    secrets.append(&mut f.secrets_to_save);
                }
                TabKind::Diff(d) => {
                    d.poll();
                    secrets.append(&mut d.take_secrets());
                }
                TabKind::WhatsNew(_) => {}
            }
        }
        if let Some(info) = infos.pop() {
            self.notify(info, false);
        }
        if let Some(notice) = notices.pop() {
            self.notify(notice, true);
        }
        if let Some(id) = ask_root {
            self.ask_root_password(id);
        }
        // Lo que se está subiendo por haberlo soltado sobre un terminal.
        let mut dropped = self.uploads.poll();
        dropped.sort_by_key(|(_, is_error)| *is_error);
        if let Some((text, is_error)) = dropped.pop() {
            self.notify(text, is_error);
        }
        self.poll_tunnels(ui.ctx(), &mut secrets);
        self.poll_browsers(ui.ctx(), &mut secrets);
        self.serve_terminals(ui.ctx());
        self.keep_old_algorithms();
        if let Some(run) = self.fleet_window.as_mut().and_then(|w| w.run.as_mut()) {
            run.poll();
            secrets.append(&mut run.secrets_to_save);
            if !run.is_finished() {
                // Los segundos de cada equipo siguen corriendo.
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            }
        }
        self.sync_x_server(ui.ctx());
        self.store_secrets(secrets);
        self.keepass_poll(ui.ctx());
        self.bitwarden_poll(ui.ctx());
        self.os_unlock_poll(ui.ctx());
        self.os_notices_poll(ui.ctx(), true);
        self.term_tools_poll(ui.ctx(), true);
        self.note_background_activity();
        // Lo que está pasando ahora mismo, para el panel y para el
        // contador de la barra de estado (véase `activity_view`).
        self.activity_tick(ui.ctx());
        self.crash_tick();
        self.sync_sftp_views();
        self.keep_explorers_awake(ui.ctx());
        self.serve_sftp_tabs();
        self.auto_reconnect(ui.ctx());
        self.connect_all_tick(ui.ctx());
        self.workspaces_tick();
        self.sync_saved_tabs();
        self.whats_new_tick();

        // --- Disposición --------------------------------------------------
        // La barra de arriba hace de barra de título si no está la del
        // sistema (véase `titlebar`).
        let title_bar = titlebar::TitleBar::begin(ui.ctx(), &self.settings);
        let toolbar = egui::Panel::top("toolbar")
            .frame(title_bar.frame(ui.style()))
            .show(ui, |ui| {
                title_bar.toolbar(ui, |ui, fit| self.toolbar(ui, fit))
            });
        refocus::bar(ui, toolbar.response.rect, None);
        let status = egui::Panel::bottom("status")
            .frame(chrome::bar_frame(ui.style()))
            .show(ui, |ui| self.status_bar(ui));
        refocus::bar(ui, status.response.rect, None);
        let sidebar = egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(self.main_window.tree_width())
            .size_range(main_window::TREE_WIDTHS)
            .show(ui, |ui| self.sidebar(ui));
        self.main_window
            .note_tree_width(sidebar.response.rect.width());
        egui::CentralPanel::default().show(ui, |ui| {
            if self.tabs.is_empty() {
                self.welcome(ui);
            } else {
                self.fix_active();
                let top = ui.available_rect_before_wrap();
                self.tab_bar(ui);
                ui.separator();
                refocus::bar(ui, top.with_max_y(ui.cursor().top()), None);
                self.content_size = ui.available_size();
                // Mosaico, si la pestaña activa es uno de sus terminales y
                // hay al menos dos; si no, la pestaña activa a solas.
                let tiles = self.split_tiles();
                if tiles.len() >= 2 && tiles.contains(&self.active) {
                    self.split_view_ui(ui, &tiles);
                } else if self.detached_only_ui(ui) {
                    // Todas van sueltas: lo dice la ventana principal.
                } else {
                    // El color de la carpeta o del equipo, bien a la vista
                    // sobre lo que se está escribiendo.
                    if let Some(color) = self
                        .tabs
                        .get(self.active)
                        .and_then(|t| t.session.as_ref())
                        .and_then(|s| s.color)
                    {
                        let (band, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 3.0),
                            egui::Sense::hover(),
                        );
                        let color = chrome::visible_on(color.color32(), ui.visuals().panel_fill);
                        ui.painter().rect_filled(band, 1.0, color);
                    }
                    self.active_tab_ui(ui);
                }
            }
        });
        title_bar.finish(ui.ctx());
        if titlebar::TitleBar::take_refocus(ui.ctx()) {
            self.focus_active_terminal();
        }

        // --- Ventanas y diálogos ------------------------------------------
        let ctx = ui.ctx().clone();
        if let Some(editor) = &mut self.editor {
            editor.embedded_rdp = crate::HAS_EMBEDDED_RDP && self.settings.rdp_embedded;
            match editor.show(&ctx, &mut self.tree, &mut self.vault) {
                // «🩺 Probar conexión…» desde la ficha, con lo que tenga.
                EditorResult::Open if std::mem::take(&mut editor.diagnose) => {
                    let (raw, parent) = (editor.to_diagnose(&self.tree), editor.parent);
                    self.open_diagnostics(raw, parent, None);
                }
                EditorResult::Open => {}
                EditorResult::Cancelled => self.editor = None,
                // Sin guardar nada: ni se toca el árbol ni lo elegido en él.
                EditorResult::ConnectTemporary(session) => {
                    self.editor = None;
                    self.connect(*session, None);
                }
                EditorResult::Saved { connect } => {
                    let saved = editor.session.clone();
                    self.selected = Some(saved.id);
                    self.editor = None;
                    self.save_tree();
                    // Se usa tal como se conecta: con lo heredado de su carpeta.
                    let session = self.tree.resolved_session(saved.id).unwrap_or(saved);
                    // Las pestañas ya abiertas de este equipo toman al
                    // momento su nuevo fondo y su barra de información.
                    for tab in &mut self.tabs {
                        let Some(open) = tab.session.as_mut().filter(|s| s.id == session.id) else {
                            continue;
                        };
                        open.server_info = session.server_info;
                        open.backdrop = session.backdrop.clone();
                        open.color = session.color;
                        if let TabKind::Terminal(term) = &mut tab.kind {
                            term.set_backdrop(session.backdrop.as_ref());
                        }
                    }
                    if connect {
                        self.connect(session, None);
                    }
                }
            }
        }
        self.temp_connect_ui(&ctx);
        self.hosts_bulk_ui(&ctx);
        self.notes_window_ui(&ctx);
        if let Some(win) = &mut self.keys_window
            && !win.show(&ctx)
        {
            self.keys_window = None;
            self.focus_active_terminal();
        }
        if self.themes_window.is_some() {
            let system_dark = self.system_dark();
            if let Some(win) = &mut self.themes_window
                && !win.show(&ctx, &mut self.themes, &mut self.settings, system_dark)
            {
                self.themes_window = None;
                self.focus_active_terminal();
            }
            // La ventana aplica por su cuenta lo que se elige o se edita en
            // ella: aquí solo se anota cuál toca, para no pisarle la vista
            // previa de lo que está sin guardar.
            self.applied_theme = Some(self.settings.active_theme(system_dark).to_string());
        }
        if let Some(win) = &mut self.settings_window {
            let proxy_vault = ProxyVault {
                open: self.vault.is_some(),
                stored: self
                    .vault
                    .as_ref()
                    .is_some_and(|v| v.contains(crate::proxy::PASSWORD_KEY)),
            };
            // Los perfiles del navegador se llaman por el identificador del
            // equipo: la lista de los ajustes necesita el árbol para poner
            // su nombre (véase `browser_view::ProfileHosts`).
            let tree = &self.tree;
            let name = |id: Uuid| tree.session(id).map(|s| s.display_name());
            let hosts = browser_view::ProfileHosts { name: &name };
            let (open, changed, mut request) =
                win.show(&ctx, &mut self.settings, proxy_vault, hosts);
            if let Some(order) = request.os_unlock.take() {
                self.os_unlock_order(order);
            }
            if let Some(password) = &request.proxy_password
                && let Some(vault) = &mut self.vault
            {
                let result = if password.is_empty() {
                    vault.remove(crate::proxy::PASSWORD_KEY)
                } else {
                    vault.set(crate::proxy::PASSWORD_KEY, password)
                };
                match result {
                    Ok(()) if password.is_empty() => {
                        self.notify(tr("Contraseña del proxy borrada del baúl"), false)
                    }
                    Ok(()) => self.notify(tr("Contraseña del proxy guardada en el baúl"), false),
                    Err(e) => self.notify(
                        trf!("No se pudo guardar: {error}", error = format!("{e:#}")),
                        true,
                    ),
                }
            }
            if changed {
                self.settings.highlight.sanitize();
                crate::highlight::set(&self.settings.highlight);
                crate::terminal::set_link_click(self.settings.link_click);
                crate::terminal::set_paste_guard(self.settings.confirm_paste);
                crate::terminal::set_integration(&self.settings.term_integration);
                crate::terminal::set_images(self.settings.term_images);
                self.xhost.configure(
                    self.settings.x_server.embedded,
                    self.settings.x_server.listen_local,
                );
            }
            if request.open_x_server && self.settings.x_server.embedded {
                // Si ya está en marcha, se enseña su pestaña.
                self.xhost.server();
                if let Some(index) = self.tabs.iter().position(|t| t.x_server) {
                    self.active = index;
                }
            }
            if changed {
                self.settings_changed();
            }
            if request.open_server_bar {
                self.server_bar_window = Some(ServerBarWindow::general());
            }
            if request.open_themes {
                self.open_themes_window();
            }
            if request.open_transfer {
                self.transfer_window = Some(TransferWindow::default());
            }
            if request.open_sync {
                self.open_sync_window();
            }
            if request.open_shares {
                self.open_share_window();
            }
            if request.open_copy_tasks {
                self.open_copy_tasks();
            }
            if request.open_net_profiles {
                self.open_net_profiles();
            }
            if request.open_crashes {
                self.open_crashes();
            }
            if request.open_whats_new {
                // Los ajustes se quitan de en medio: la pestaña va detrás.
                self.settings_window = None;
                self.open_whats_new();
            }
            if let Some(folder) = request.open_folder {
                let _ = std::fs::create_dir_all(&folder);
                if let Err(e) = crate::paths::open_with_system(&folder) {
                    self.notify(
                        trf!(
                            "No se pudo abrir {ruta}: {error}",
                            ruta = folder.display(),
                            error = e
                        ),
                        true,
                    );
                }
            }
            if !open {
                self.settings_window = None;
                self.focus_active_terminal();
            }
        }
        if let Some(win) = &mut self.transfer_window {
            let (open, request) = win.show(&ctx);
            match request {
                TransferRequest::None => {}
                TransferRequest::Imported(folder) => {
                    let id = folder.id;
                    self.tree.insert(None, Node::Folder(*folder));
                    self.selected = Some(id);
                    self.save_tree();
                }
                TransferRequest::Restored => self.reload_config(&ctx),
            }
            if !open {
                self.transfer_window = None;
                self.focus_active_terminal();
            }
        }
        self.server_bar_tick(&ctx);
        if let Some(win) = &mut self.macros_window {
            let can_run = matches!(
                self.tabs.get(self.active).map(|t| &t.kind),
                Some(TabKind::Terminal(t)) if t.is_connected()
            );
            let (open, request) = win.show(&ctx, &mut self.macros, can_run);
            if !open {
                self.macros_window = None;
                self.focus_active_terminal();
            }
            if let MacroRequest::Run(id) = request {
                self.run_macro(id);
            }
        }
        self.tunnels_window_ui(&ctx);
        self.crash_window_ui(&ctx);
        self.update_window_ui(&ctx);
        self.term_tools_windows(&ctx);
        self.vault_guard(&ctx);
        self.fleet_window_ui(&ctx);
        self.connect_all_ui(&ctx);
        self.dashboard_ui(&ctx);
        self.copy_tasks_ui(&ctx);
        self.net_profiles_ui(&ctx);
        self.watch_ui(&ctx);
        self.activity_ui(&ctx);
        self.containers_ui(&ctx);
        self.diagnostics_ui(&ctx);
        self.sync_window_ui(&ctx);
        self.share_window_ui(&ctx);
        self.inventory_window_ui(&ctx);
        if self.shows_dialog(detach::Dialog::Palette, None) {
            self.palette_ui(&ctx);
        }
        self.editor_dialogs_ui(&ctx);
        if self.shows_dialog(detach::Dialog::Close, None) {
            self.close_confirm_ui(&ctx);
        }
        if self.shows_dialog(detach::Dialog::Reconnect, None) {
            self.reconnect_confirm_ui(&ctx);
        }
        self.term_drop_ui(&ctx);
        self.workspaces_ui(&ctx);
        self.quit_guard(&ctx);
        self.launch_ui(&ctx);
        self.recorded_macro_ui(&ctx);
        if self.shows_dialog(detach::Dialog::Snippet, None) {
            self.snippet_prompt_ui(&ctx);
        }
        if let Some(editor) = &mut self.folder_editor {
            match editor.show(&ctx, &mut self.tree, &mut self.vault) {
                FolderResult::Open => {}
                FolderResult::Cancelled => self.folder_editor = None,
                FolderResult::Saved(id) => {
                    self.selected = Some(id);
                    self.folder_editor = None;
                    self.save_tree();
                    // (Su color lo llevan las pestañas de sus equipos.)
                    self.refresh_tab_colors();
                }
            }
        }
        self.credentials_reuse_tick();
        self.confirm_delete_ui(&ctx);
        self.rdp_prompt_ui(&ctx);
        self.vault_dialog_ui(&ctx);
        if self.shows_dialog(detach::Dialog::Prompt, None) {
            self.prompt_ui(&ctx);
        }
        self.refocus_after_bars(&ctx);
        // Las ventanas de las pestañas sueltas, dentro de este fotograma.
        self.detached_windows_ui(&ctx);
        self.settings_tick(&ctx);
        // Por encima de todo lo demás.
        self.greeting_ui(&ctx);
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.greeting_input(raw_input);
    }
}

/// Datos de una pestaña para las variables de los snippets.
/// Bytes que se envían al conectar a un equipo: sus órdenes, con las
/// variables de los snippets ya sustituidas y un Intro al final.
fn on_connect_bytes(session: &Session) -> Vec<u8> {
    let context = crate::macros::SnippetContext {
        host: session.host.trim().to_string(),
        port: session.port.to_string(),
        user: session.username.trim().to_string(),
        name: session.display_name(),
    };
    let mut text = session.on_connect.trim_end().to_string();
    text.push('\n');
    let expanded = crate::macros::expand(&text, &context, &[], chrono::Local::now());
    crate::macros::decode(&expanded)
}

fn snippet_context(tab: &Tab) -> crate::macros::SnippetContext {
    match &tab.session {
        Some(session) => crate::macros::SnippetContext {
            host: session.host.trim().to_string(),
            port: session.port.to_string(),
            user: session.username.trim().to_string(),
            name: session.display_name(),
        },
        // Terminal local.
        None => crate::macros::SnippetContext {
            host: "localhost".into(),
            port: String::new(),
            user: ["USER", "USERNAME", "LOGNAME"]
                .iter()
                .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
                .or_else(|| {
                    crate::paths::home_dir()
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                })
                .unwrap_or_default(),
            name: tab.title.clone(),
        },
    }
}

/// Botón de la cabecera del terminal que abre el menú de difusión.
fn broadcast_button(
    ui: &mut egui::Ui,
    broadcast: &mut Broadcast,
    terminals: &[(u64, String, bool)],
    current: u64,
) {
    use egui::containers::menu::{MenuButton, MenuConfig};
    let receivers = terminals
        .iter()
        .filter(|(id, ..)| broadcast.includes(*id))
        .count();
    let label = if !broadcast.enabled {
        RichText::new(tr("📡 Difusión"))
    } else if broadcast.includes(current) && receivers > 1 {
        RichText::new(trf!("📡 Escribiendo en {receivers} terminales", receivers))
            .color(warn_color())
            .strong()
    } else if broadcast.includes(current) {
        RichText::new(tr("📡 Difusión: no hay más terminales")).color(warn_color())
    } else {
        RichText::new(tr("📡 Difusión activa (este terminal no)")).color(warn_color())
    };
    // El menú no se cierra al marcar casillas: se suelen marcar varias.
    let config = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let (response, _) = MenuButton::new(label).config(config).ui(ui, |ui| {
        ui.set_min_width(300.0);
        ui.set_max_width(340.0);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        ui.checkbox(
            &mut broadcast.enabled,
            tr("Escribir a la vez en varios terminales"),
        );
        ui.weak(tr(
            "Lo que teclees, pegues o lances con un snippet en uno de ellos se envía también a \
             los demás.",
        ));
        ui.add_enabled_ui(broadcast.enabled, |ui| {
            ui.radio_value(
                &mut broadcast.all,
                true,
                tr("En todos los terminales abiertos"),
            );
            ui.radio_value(&mut broadcast.all, false, tr("Solo en los que elija:"));
            ui.add_enabled_ui(!broadcast.all, |ui| {
                ui.indent("broadcast_tabs", |ui| {
                    for (id, title, connected) in terminals {
                        let mut on = broadcast.chosen.contains(id);
                        // Frases enteras: cada idioma las ordena a su manera.
                        let text = match (*id == current, *connected) {
                            (true, true) => trf!("{title} (este)", title),
                            (true, false) => trf!("{title} (este) · sin conexión", title),
                            (false, false) => trf!("{title} · sin conexión", title),
                            (false, true) => title.clone(),
                        };
                        if ui.checkbox(&mut on, text).changed() {
                            if on {
                                broadcast.chosen.insert(*id);
                            } else {
                                broadcast.chosen.remove(id);
                            }
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.small_button(tr("Todos")).clicked() {
                            broadcast.chosen = terminals.iter().map(|(id, ..)| *id).collect();
                        }
                        if ui.small_button(tr("Ninguno")).clicked() {
                            broadcast.chosen.clear();
                        }
                    });
                });
            });
        });
    });
    response.on_hover_text(tr("Enviar lo que escribes a varios terminales a la vez"));
}

/// `true` si el terminal de esta sesión lleva la barra de información del
/// servidor: solo terminales SSH, y solo si ni las preferencias ni la propia
/// sesión la desactivan.
fn wants_server_bar(config: &crate::monitor::ServerBar, session: &Session) -> bool {
    config.enabled && session.protocol == Protocol::Ssh && session.server_info
}

#[cfg(test)]
mod tests {
    use super::{
        ActivePrompt, App, Prompts, Protocol, RdpPrompt, Session, Uuid, Vault, oneshot,
        rdp_error_summary, reconnect_delay, split_grid, worth_retrying,
    };
    use crate::temporary::Secrets;
    use crate::totp::Totp;

    /// RDP, VNC, FTP y SSH conectan con lo que se escribió en la ficha de una
    /// conexión temporal, aunque el baúl esté bloqueado o tenga otra cosa.
    #[test]
    fn a_temporary_connection_uses_what_was_typed() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = Vault::create(&dir.path().join("vault.json"), "maestra").unwrap();
        let totp = Totp::parse("JBSWY3DPEHPK3PXP").unwrap();
        let mut secrets = Secrets::default();
        secrets.password = "la escrita".into();
        secrets.totp = Some(totp.clone());
        for protocol in [
            Protocol::Rdp,
            Protocol::Vnc,
            Protocol::Ftp,
            Protocol::Ssh,
            Protocol::Sftp,
        ] {
            let mut session = Session {
                protocol,
                temporary: true,
                secrets: secrets.clone().held(),
                ..Default::default()
            };
            let creds = App::creds_with(&session, None);
            assert_eq!(
                creds.password.as_deref(),
                Some("la escrita"),
                "{protocol:?}"
            );
            assert_eq!(creds.totp.map(|t| t.code_at(59)), Some(totp.code_at(59)));
            vault.set(&session.password_key(), "la del baúl").unwrap();
            let creds = App::creds_with(&session, Some(&vault));
            assert_eq!(
                creds.password.as_deref(),
                Some("la escrita"),
                "{protocol:?}"
            );
            // Sin nada escrito vale la del baúl (la de su carpeta), y con el
            // baúl bloqueado se pregunta.
            session.secrets = None;
            let creds = App::creds_with(&session, Some(&vault));
            assert_eq!(creds.password.as_deref(), Some("la del baúl"));
            assert_eq!(App::creds_with(&session, None).password, None);
        }
    }

    /// La ventana que pide la contraseña del cliente RDP externo solo ofrece
    /// guardarla si se puede guardar.
    #[test]
    fn the_rdp_password_window_offers_saving_only_when_it_can() {
        let texts = |session: Session, vault_open: bool| -> Vec<String> {
            let mut prompt = RdpPrompt {
                session,
                password: String::new(),
                save: vault_open,
                focused: true,
            };
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(Default::default(), |ui| prompt.save_row(ui, vault_open));
            output.textures_delta.clear();
            let mut texts = vec![];
            for clipped in &output.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    texts.push(text.galley.text().to_string());
                }
            }
            texts
        };
        let saved = Session::default();
        assert_eq!(texts(saved.clone(), true), ["Guardar en el baúl cifrado"]);
        assert_eq!(texts(saved, false), ["Baúl bloqueado: no se guardará."]);
        let temporary = Session {
            temporary: true,
            ..Default::default()
        };
        let credential = Session {
            credential: Some(Uuid::new_v4()),
            ..Default::default()
        };
        for session in [temporary, credential] {
            assert!(texts(session.clone(), true).is_empty());
            assert!(texts(session, false).is_empty());
        }
    }

    /// Los equipos que pasan por un salto nuevo preguntan todos por él: se
    /// contesta una vez, y solo vale para esa clave de ese equipo.
    #[test]
    fn the_same_unknown_key_is_asked_about_once() {
        let ask = |host: &str, port, fingerprint: &str| {
            let (reply, answer) = oneshot::channel();
            let prompt = ActivePrompt::HostKey {
                host: host.into(),
                port,
                algorithm: "ssh-ed25519".into(),
                fingerprint: fingerprint.into(),
                reply: Some(reply),
            };
            (prompt, answer)
        };
        let (answered, _) = ask("salto", 22, "SHA256:a");
        for (host, port, fingerprint, same) in [
            ("salto", 22, "SHA256:a", true),
            ("salto", 22, "SHA256:b", false),
            ("salto", 2222, "SHA256:a", false),
            ("otro", 22, "SHA256:a", false),
        ] {
            // Vale lo mismo que se confíe que que no.
            for trusted in [true, false] {
                let (mut prompt, mut answer) = ask(host, port, fingerprint);
                prompt.answer_alike(&answered, trusted);
                let case = format!("{host}:{port} {fingerprint} {trusted}");
                assert_eq!(answer.try_recv().ok(), same.then_some(trusted), "{case}");
                assert_eq!(prompt.abandoned(), same, "{case}");
            }
        }
    }

    /// Una pregunta que se quita sola mientras se escribe en ella no deja su
    /// ventana (ni el teclado con ella) a la que viene detrás.
    #[test]
    fn every_question_has_a_window_of_its_own() {
        let mut prompts = Prompts::default();
        let mut ask = |title: &str| {
            let (reply, answer) = oneshot::channel();
            prompts.waiting.push_back(ActivePrompt::Secret {
                title: title.into(),
                message: String::new(),
                echo: false,
                allow_save: false,
                value: String::new(),
                save: false,
                focused: false,
                reply: Some(reply),
            });
            answer
        };
        let (first, _second) = (ask("una"), ask("otra"));
        let window = prompts.window();
        prompts.skip_abandoned();
        assert_eq!(prompts.window(), window);
        drop(first);
        prompts.skip_abandoned();
        assert_ne!(prompts.window(), window);
        assert!(matches!(
            prompts.next(),
            Some(ActivePrompt::Secret { title, .. }) if title == "otra"
        ));
        assert!(prompts.is_empty());
    }

    #[test]
    fn split_view_grid() {
        // Automático: lo más cuadrado posible.
        assert_eq!(split_grid(2, 0), (2, 1));
        assert_eq!(split_grid(3, 0), (2, 2));
        assert_eq!(split_grid(4, 0), (2, 2));
        assert_eq!(split_grid(5, 0), (3, 2));
        assert_eq!(split_grid(9, 0), (3, 3));
        assert_eq!(split_grid(10, 0), (4, 3));
        // Con las columnas que pida el usuario (nunca más que terminales).
        assert_eq!(split_grid(4, 1), (1, 4));
        assert_eq!(split_grid(5, 4), (4, 2));
        assert_eq!(split_grid(2, 4), (2, 1));
        assert_eq!(split_grid(0, 0), (1, 1));
    }

    #[test]
    fn reconnection_policy() {
        // Cortes de red: se reintenta, cada vez con más espera.
        assert!(worth_retrying("Connection reset by peer"));
        assert!(worth_retrying(
            "Tiempo de espera agotado conectando a 10.0.0.5:22"
        ));
        assert!(worth_retrying(
            "El último salto no pudo abrir la conexión con x:22: refused"
        ));
        assert!(reconnect_delay(0) < reconnect_delay(3));
        assert_eq!(reconnect_delay(99), reconnect_delay(5));
        // Autenticación o confianza: insistir puede bloquear la cuenta.
        assert!(!worth_retrying(
            "Autenticación fallida: contraseña incorrecta"
        ));
        assert!(!worth_retrying("Autenticación cancelada"));
        assert!(!worth_retrying(
            "El servidor rechazó la clave /home/u/.ssh/id"
        ));
        assert!(!worth_retrying("Clave de host rechazada por el usuario"));
        assert!(!worth_retrying(
            "Ninguna clave del agente fue aceptada por el servidor"
        ));
    }

    #[test]
    fn freerdp_log_summary() {
        let log = "[12:36:09:851] [1:2] [WARN][com.freerdp.client.x11] - [f]: aviso\n\
                   [12:36:09:872] [1:2] [ERROR][com.freerdp.core] - [get_next_addrinfo]: ERRCONNECT_CONNECT_FAILED [0x00020006]\n\
                   [12:36:09:872] [1:2] [ERROR][com.freerdp.core] - [get_next_addrinfo]: ERRCONNECT_CONNECT_FAILED [0x00020006]\n\
                   [12:36:09:872] [1:2] [ERROR][com.freerdp.core.nego] - [nego_connect]: Failed to connect\n\
                   [12:36:09:873] [1:2] [ERROR][x] - [y]: tercero\n";
        assert_eq!(
            rdp_error_summary(log),
            "ERRCONNECT_CONNECT_FAILED [0x00020006] · Failed to connect"
        );
        assert_eq!(rdp_error_summary("sin errores"), "");
    }
}
