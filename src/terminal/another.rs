//! «Otra consola aquí» visto desde el terminal: cuándo se puede pedir, por
//! qué conexión iría la nueva y dónde empezaría. Se pide en el menú o con su
//! atajo, y la abre la aplicación (véase `ui::console_view`).

use std::sync::Weak;

use super::{ConnState, TerminalView, dir_from_title};
use crate::console::Place;
use crate::i18n::tr;
use crate::keymap::Action;
use crate::model::Tunnel;
use crate::ssh::{SshConnection, SshHandle};
use crate::tunnels::TunnelStatus;

/// Una pestaña de un contenedor.
#[derive(Default)]
pub(super) struct Container {
    /// Es una shell: otra consola es otra shell en el mismo. (Si no, es su
    /// registro.)
    shell: bool,
    /// Por dónde va. (No está en `TerminalView::ssh` porque es del equipo: la
    /// barra de información y SFTP se abrirían sobre él y no sobre el
    /// contenedor.) La pestaña no la mantiene abierta.
    carrier: Weak<SshConnection>,
}

impl TerminalView {
    /// El terminal se abre en una carpeta que ya se ha elegido, la de otro o
    /// una del explorador: no envía las órdenes al conectar.
    pub fn stay_in_place(&mut self) {
        self.placed = true;
    }

    /// La pestaña es de un contenedor: una shell o, si no, su registro.
    pub fn set_container(&mut self, shell: bool) {
        self.container = Some(Container {
            shell,
            ..Default::default()
        });
    }

    pub(super) fn set_carrier(&mut self, connection: Weak<SshConnection>) {
        if let Some(container) = &mut self.container {
            container.carrier = connection;
        }
    }

    /// La conexión SSH por la que va, mientras esté conectado. Vale también
    /// la del equipo de un contenedor: el `localhost` que escribe lo que
    /// corre dentro no es el de esta máquina, y si se llega a él es por ahí.
    pub fn carrier(&self) -> Option<SshHandle> {
        if self.state != ConnState::Connected {
            return None;
        }
        match &self.container {
            Some(container) => container.carrier.upgrade(),
            None => self.ssh.clone(),
        }
    }

    /// Los túneles de su conexión, cada uno con cómo está. `own` son los de la
    /// ficha con la que se abrió la pestaña; la consola que se suma a una
    /// conexión que ya llevaba túneles cuenta esos, que pueden ser otros (la
    /// ficha ha cambiado entretanto).
    pub fn tunnels_of<'a>(
        &'a self,
        own: &'a [Tunnel],
    ) -> impl Iterator<Item = (&'a Tunnel, &'a Option<TunnelStatus>)> {
        let own = self.carried.as_deref().unwrap_or(own);
        own.iter().zip(&self.tunnels)
    }

    /// Se puede abrir otra consola desde aquí: está conectado por SSH.
    pub fn offers_console(&self) -> bool {
        self.container.as_ref().is_none_or(|c| c.shell) && self.carrier().is_some()
    }

    /// La conexión por la que iría.
    pub fn console_link(&self) -> Option<SshHandle> {
        self.carrier().filter(|_| self.offers_console())
    }

    /// Dónde empezaría: en la carpeta de esta, si se sabe. `user` es el
    /// usuario con el que se entró.
    pub fn console_place(&self, user: &str) -> Option<Place> {
        // Con tmux la sabe él: la que hubiera dicho una shell de dentro
        // puede ser de otro panel.
        if let Some(client) = &self.tmux.client {
            return Some(Place::Pane(client.clone()));
        }
        if self.tmux.session.is_some() {
            return None;
        }
        let told = self.parser.callbacks();
        let dir = match &told.cwd {
            Some(dir) => dir.clone(),
            None => {
                let dir = dir_from_title(&told.title)?;
                // «~» es la carpeta de quien sale en el título: la de root
                // tras un `sudo -i`, por ejemplo, no es la de la consola.
                if dir.starts_with('~') && !is_user(user_in_title(&told.title), user) {
                    return None;
                }
                dir
            }
        };
        Some(Place::Folder(dir))
    }

    /// Se ha pedido «Otra consola aquí» (lo recoge la aplicación).
    pub fn take_console_request(&mut self) -> bool {
        std::mem::take(&mut self.console_requested)
    }

    /// Pide otra consola con el atajo. Donde no puede ser, dice por qué.
    pub(super) fn request_console(&mut self, now: f64) {
        if self.offers_console() {
            self.console_requested = true;
        } else {
            let text = tr("Para abrir otra consola hace falta un terminal SSH conectado");
            self.notice.show(text, now);
        }
    }
}

/// «Otra consola aquí» en un menú, el del terminal o el de su pestaña.
/// Devuelve si se ha elegido.
pub fn menu_entry(ui: &mut egui::Ui) -> bool {
    let shortcut = crate::keymap::current().first(Action::Console);
    let button = egui::Button::new(tr("🗗 Otra consola aquí")).shortcut_text(shortcut);
    let hint =
        tr("Abre otra pestaña por esta misma conexión y en la misma carpeta, sin volver a entrar");
    let chosen = ui.add(button).on_hover_text(hint).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// El usuario de un título como `ana@web: ~/proyecto` (delante puede llevar
/// el nombre de un `chroot`, entre paréntesis).
fn user_in_title(title: &str) -> &str {
    let before = title.split('@').next().unwrap_or_default();
    let last = before.rsplit(|c: char| c.is_whitespace() || c == ')');
    last.into_iter().next().unwrap_or_default()
}

/// `shown`, como sale en el título, es el usuario con el que se entró (que
/// puede llevar su dominio: `ana@empresa.es`, `EMPRESA\\ana`). Si no consta
/// con cuál se entró, vale cualquiera que no sea root.
fn is_user(shown: &str, user: &str) -> bool {
    let plain = |name: &str| {
        let name = name.rsplit('\\').next().unwrap_or_default();
        name.split('@').next().unwrap_or_default().to_lowercase()
    };
    let user = user.trim();
    if user.is_empty() {
        return shown != "root";
    }
    plain(shown) == plain(user)
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;

    use super::super::{TermBackend, TermCmd, TermEvent};
    use super::*;

    struct Fake {
        view: TerminalView,
        events: std::sync::mpsc::Sender<TermEvent>,
        sent: mpsc::UnboundedReceiver<TermCmd>,
    }

    fn fake() -> Fake {
        let (cmd, sent) = mpsc::unbounded_channel();
        let (events, rx) = std::sync::mpsc::channel();
        let view = TerminalView::new(TermBackend { cmd, events: rx });
        Fake { view, events, sent }
    }

    impl Fake {
        fn say(&mut self, text: &str) {
            let data = text.as_bytes().to_vec();
            self.events.send(TermEvent::Data(data)).unwrap();
            self.view.poll();
        }

        fn typed(&mut self) -> Vec<u8> {
            let mut out = vec![];
            while let Ok(command) = self.sent.try_recv() {
                if let TermCmd::Input(data) = command {
                    out.extend(data);
                }
            }
            out
        }
    }

    fn folder(path: &str) -> Option<Place> {
        Some(Place::Folder(path.into()))
    }

    #[test]
    fn the_new_console_starts_where_this_one_is() {
        let mut fake = fake();
        assert_eq!(fake.view.console_place("ana"), None, "no ha dicho nada");
        fake.say("\x1b]0;ana@web: ~/proyecto\x07");
        assert_eq!(fake.view.console_place("ana"), folder("~/proyecto"));
        fake.say("\x1b]0;(pruebas)ana@web: ~\x07");
        assert_eq!(fake.view.console_place("ana"), folder("~"));
        // La carpeta de inicio de root no es la de la consola nueva, que
        // entra con el usuario de siempre; una ruta entera sí vale.
        fake.say("\x1b]0;root@web: ~/copias\x07");
        assert_eq!(fake.view.console_place("ana"), None);
        fake.say("\x1b]0;root@web: /var/log\x07");
        assert_eq!(fake.view.console_place("ana"), folder("/var/log"));
        assert!(is_user("ana", "ana@empresa.es") && is_user("EMPRESA\\ana", "EMPRESA\\Ana"));
        assert!(is_user("ana", "") && !is_user("root", "") && !is_user("eva", "ana"));
        // La que se anuncia con todas las letras (OSC 7) manda.
        fake.say("\x1b]7;file://web/srv/A%C3%B1o%20nuevo\x07");
        assert_eq!(fake.view.console_place("ana"), folder("/srv/Año nuevo"));
    }

    #[test]
    fn with_tmux_the_folder_is_the_one_of_its_pane() {
        let mut fake = fake();
        fake.say("\x1b]7;file://web/srv\x07");
        // Enganchada, pero sin saber aún desde qué cliente.
        fake.view.tmux.session = Some("trabajo".into());
        assert_eq!(fake.view.console_place("ana"), None);
        fake.view.tmux.client = Some("/dev/pts/3".into());
        let pane = Place::Pane("/dev/pts/3".into());
        assert_eq!(fake.view.console_place("ana"), Some(pane));
    }

    /// Sin conexión SSH no hay por dónde abrirla: el atajo lo dice.
    #[test]
    fn without_a_connection_the_shortcut_says_why() {
        let mut fake = fake();
        fake.view.request_console(1.0);
        assert!(!fake.view.take_console_request());
        assert!(fake.view.notice.alpha(1.0) > 0.0);
        // Un terminal conectado que no va por SSH (local, Telnet, serie, la
        // orden de un contenedor de esta máquina).
        fake.events.send(TermEvent::Connected(None)).unwrap();
        fake.view.poll();
        assert!(!fake.view.offers_console() && fake.view.console_link().is_none());
        fake.view.set_container(true);
        fake.view.request_console(9.0);
        assert!(!fake.view.take_console_request());
        assert!(fake.typed().is_empty());
    }

    /// Las órdenes al conectar sacarían a la consola de su carpeta: no se
    /// envían. Al reconectar, que empieza en la de inicio, sí.
    #[test]
    fn the_startup_commands_do_not_move_it_from_its_folder() {
        let mut fake = fake();
        fake.view.set_on_connect(b"cd /srv\r".to_vec());
        fake.view.stay_in_place();
        let running = vec![(Default::default(), crate::tunnels::TunnelStatus::Active)];
        fake.events.send(TermEvent::Tunnels(running)).unwrap();
        fake.events.send(TermEvent::Connected(None)).unwrap();
        fake.view.poll();
        assert!(fake.view.login_wait.is_none());
        // Y cuenta con los túneles que ya había.
        assert_eq!(fake.view.tunnels.len(), 1);

        let (cmd, _sent) = mpsc::unbounded_channel();
        let (events, rx) = std::sync::mpsc::channel();
        fake.view
            .restart(TermBackend { cmd, events: rx }, "de nuevo");
        events.send(TermEvent::Connected(None)).unwrap();
        fake.view.poll();
        assert!(fake.view.login_wait.is_some());
        assert!(fake.view.tunnels.is_empty());
    }
}
