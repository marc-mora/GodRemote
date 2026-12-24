//! «💻 Abrir terminal aquí» y «📋 Copiar la ruta», en el menú de una entrada
//! de la lista y en el del hueco, que es el de la carpeta que se ve.
//!
//! La consola la abre la aplicación (véase `ui::console_view`) con la
//! conexión de ese panel, que se le presta: no hay que volver a entrar ni
//! hace falta un terminal abierto. Entra con el usuario de siempre, también
//! si el panel está leyendo como root.

use std::path::Path;

use tokio::sync::oneshot;

use super::{FileRef, ListMenu, Place, SftpView};
use crate::i18n::tr;
use crate::sftp::SftpCmd;
use crate::ssh::SshHandle;

/// Una consola que se ha pedido en una carpeta del servidor.
pub struct ConsoleHere {
    pub folder: FileRef,
    /// La conexión de ese panel, que llega cuando su tarea contesta.
    pub connection: oneshot::Receiver<SshHandle>,
}

impl std::fmt::Debug for ConsoleHere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ConsoleHere").field(&self.folder).finish()
    }
}

/// Lo que se elige en esas entradas del menú.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Here {
    /// Una consola en esta carpeta de la lista; `None`: en la que se ve.
    Console(Option<String>),
    /// Copiar la ruta de lo seleccionado.
    CopySelection,
    /// Copiar la de la carpeta que se ve.
    CopyFolder,
}

/// Las dos entradas. `entry` es la fila sobre la que se ha abierto el menú
/// (su nombre y si es una carpeta) y `None` el hueco; `selected`, cuántas
/// hay seleccionadas. Sobre un fichero, «aquí» es la carpeta que se ve: con
/// la lista llena no queda hueco donde pulsar.
pub(super) fn entries(
    ui: &mut egui::Ui,
    menu: &ListMenu,
    entry: Option<(&str, bool)>,
    selected: usize,
) -> Option<Here> {
    let mut asked = None;
    if menu.remote.is_some_and(|features| features.ssh)
        && ui
            .button(tr("💻 Abrir terminal aquí"))
            .on_hover_text(tr(
                "En otra pestaña, por esta misma conexión: sin volver a entrar",
            ))
            .clicked()
    {
        let folder = entry.filter(|(_, is_dir)| *is_dir);
        asked = Some(Here::Console(folder.map(|(name, _)| name.to_string())));
    }
    let copy = if selected > 1 {
        tr("📋 Copiar las rutas")
    } else {
        tr("📋 Copiar la ruta")
    };
    if ui.button(copy).clicked() {
        asked = Some(match entry {
            Some(_) => Here::CopySelection,
            None => Here::CopyFolder,
        });
    }
    if asked.is_some() {
        ui.close();
    }
    asked
}

impl SftpView {
    /// Hace lo que se ha elegido en el menú de ese panel.
    pub(super) fn do_here(&mut self, ctx: &egui::Context, place: Place, asked: Here) {
        match asked {
            Here::Console(name) => self.ask_console(place, name.as_deref()),
            Here::CopySelection => {
                let names = match place {
                    Place::Local => self.local_sel.names(),
                    _ => self.pane(place).map_or(vec![], |pane| pane.sel.names()),
                };
                let paths = names.iter().filter_map(|name| self.file_ref(place, name));
                let paths: Vec<String> = paths.map(|file| written(&file)).collect();
                // Varias, una por línea.
                ctx.copy_text(paths.join("\n"));
            }
            Here::CopyFolder => {
                if let Some(folder) = self.folder_ref(place) {
                    ctx.copy_text(written(&folder));
                }
            }
        }
    }

    /// «Abrir terminal aquí»: lo recoge la aplicación.
    fn ask_console(&mut self, place: Place, name: Option<&str>) {
        let folder = match name {
            Some(name) => self.file_ref(place, name),
            None => self.folder_ref(place),
        };
        let (Some(folder), Some(pane)) = (folder, self.pane(place)) else {
            return;
        };
        let (reply, connection) = oneshot::channel();
        if pane.client.cmd.send(SftpCmd::Share(reply)).is_ok() {
            self.requests.console = Some(ConsoleHere { folder, connection });
        }
    }

    /// La carpeta que se ve en ese panel.
    fn folder_ref(&self, place: Place) -> Option<FileRef> {
        Some(match place {
            Place::Local => FileRef::Local(self.local_path.clone()),
            Place::Right => FileRef::Tab(self.remote.path.clone()),
            Place::Left => {
                let left = self.left.as_deref()?;
                FileRef::Host {
                    id: left.host.id,
                    path: left.pane.path.clone(),
                }
            }
        })
    }
}

/// La ruta como se escribiría a mano.
fn written(file: &FileRef) -> String {
    match file {
        FileRef::Local(path) => plain(path),
        FileRef::Tab(path) | FileRef::Host { path, .. } => path.clone(),
    }
}

/// Una ruta de este equipo sin el `\\?\` que Windows le pone delante a las
/// que resuelve él.
fn plain(path: &Path) -> String {
    let path = path.display().to_string();
    let Some(rest) = path.strip_prefix(r"\\?\") else {
        return path;
    };
    match rest.strip_prefix(r"UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => rest.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, PointerButton, Pos2, Rect, vec2};
    use tokio::sync::mpsc::UnboundedReceiver;

    use super::super::PaneHost;
    use super::*;
    use crate::sftp::{Features, RemoteEntry, SftpClient, SftpEvent};

    fn entry(name: &str, is_dir: bool) -> RemoteEntry {
        RemoteEntry {
            name: name.into(),
            is_dir,
            is_symlink: false,
            size: 10,
            mtime: None,
            permissions: None,
        }
    }

    /// Un panel conectado, viendo esa carpeta.
    fn client(folder: &str) -> (SftpClient, UnboundedReceiver<SftpCmd>) {
        let (cmd, cmds) = tokio::sync::mpsc::unbounded_channel();
        let (events, rx) = std::sync::mpsc::channel();
        let entries = vec![entry("Ñandú y más", true), entry("notas.txt", false)];
        let home = folder.to_string();
        events.send(SftpEvent::Ready { home }).unwrap();
        let path = folder.to_string();
        events.send(SftpEvent::Listing { path, entries }).unwrap();
        let client = SftpClient {
            cmd,
            events: rx,
            algorithms: Default::default(),
        };
        (client, cmds)
    }

    struct Bench {
        ctx: egui::Context,
        view: SftpView,
        right: UnboundedReceiver<SftpCmd>,
        time: f64,
        texts: Vec<(String, Rect)>,
        copied: Option<String>,
    }

    impl Bench {
        fn new() -> Self {
            let (client, right) = client("/srv/datos");
            let mut bench = Self {
                ctx: Default::default(),
                view: SftpView::new(client),
                right,
                time: 0.0,
                texts: vec![],
                copied: None,
            };
            bench.view.local_path = "/casa/ana".into();
            bench.view.local_entries.clear();
            bench.settle();
            bench
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 700.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let view = &mut self.view;
            let mut output = self.ctx.run_ui(input, |ui| view.ui(ui));
            output.textures_delta.clear();
            for command in output.platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = command {
                    self.copied = Some(text);
                }
            }
            fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        let rect = text.galley.rect.translate(text.pos.to_vec2());
                        out.push((text.galley.text().to_string(), rect));
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
                    _ => {}
                }
            }
            self.texts.clear();
            for clipped in &output.shapes {
                collect(&clipped.shape, &mut self.texts);
            }
        }

        fn settle(&mut self) {
            for _ in 0..4 {
                self.frame(vec![]);
            }
        }

        fn sees(&self, text: &str) -> bool {
            self.texts.iter().any(|(shown, _)| shown == text)
        }

        fn click(&mut self, pos: Pos2, button: PointerButton, modifiers: Modifiers) {
            self.time += 1.0;
            let press = |pressed| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            };
            let mods = Event::ModifiersChanged(modifiers);
            self.frame(vec![mods, Event::PointerMoved(pos)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]);
            self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
            self.settle();
        }

        /// Dónde está ese texto: el último pintado, que queda encima.
        fn place(&self, text: &str) -> Pos2 {
            let found = self
                .texts
                .iter()
                .rev()
                .find(|(shown, _)| shown.contains(text));
            found
                .unwrap_or_else(|| panic!("no se ve {text:?} en {:?}", self.texts))
                .1
                .center()
        }

        /// Clic derecho en ese sitio y, si se dice, en esa entrada del menú.
        fn menu(&mut self, at: Pos2, choose: Option<&str>) {
            self.click(at, PointerButton::Secondary, Modifiers::NONE);
            if let Some(text) = choose {
                let entry = self.place(text);
                self.click(entry, PointerButton::Primary, Modifiers::NONE);
            }
        }

        fn close_menu(&mut self) {
            let corner = Pos2::new(3.0, 690.0);
            self.click(corner, PointerButton::Primary, Modifiers::NONE);
        }

        /// La carpeta en la que se ha pedido una consola, comprobando que se
        /// ha pedido prestada la conexión de ese panel.
        fn console(&mut self, cmds: Option<&mut UnboundedReceiver<SftpCmd>>) -> Option<FileRef> {
            let asked = self.view.requests.console.take()?;
            let cmds = cmds.unwrap_or(&mut self.right);
            let lent = std::iter::from_fn(|| cmds.try_recv().ok())
                .filter(|cmd| matches!(cmd, SftpCmd::Share(_)))
                .count();
            assert_eq!(lent, 1);
            Some(asked.folder)
        }
    }

    const OPEN: &str = "💻 Abrir terminal aquí";
    const COPY: &str = "📋 Copiar la ruta";
    /// En el hueco de la lista de cada lado.
    const LEFT_GAP: Pos2 = Pos2::new(250.0, 400.0);
    const RIGHT_GAP: Pos2 = Pos2::new(850.0, 400.0);

    #[test]
    fn a_console_is_asked_for_in_the_folder_under_the_pointer() {
        let mut bench = Bench::new();
        let folder = |path: &str| Some(FileRef::Tab(path.into()));
        let row = bench.place("Ñandú y más");
        bench.menu(row, Some(OPEN));
        assert_eq!(bench.console(None), folder("/srv/datos/Ñandú y más"));
        // En el hueco y sobre un fichero, en la que se ve.
        for at in [RIGHT_GAP, bench.place("notas.txt")] {
            bench.menu(at, Some(OPEN));
            assert_eq!(bench.console(None), folder("/srv/datos"));
        }
        // En este equipo no hay a qué conectarse.
        bench.menu(LEFT_GAP, None);
        assert!(bench.sees(COPY) && !bench.sees(OPEN));
    }

    /// Por FTP no hay consola que abrir, pero la ruta sí se copia.
    #[test]
    fn there_are_no_consoles_over_ftp() {
        let mut bench = Bench::new();
        bench.view.remote.features.ssh = false;
        for at in [RIGHT_GAP, bench.place("Ñandú y más")] {
            bench.menu(at, None);
            assert!(bench.sees(COPY) && !bench.sees(OPEN));
            bench.close_menu();
        }
    }

    #[test]
    fn paths_are_copied_as_they_are() {
        let mut bench = Bench::new();
        let row = bench.place("notas.txt");
        bench.menu(row, Some(COPY));
        assert_eq!(bench.copied.take().unwrap(), "/srv/datos/notas.txt");
        // Varias: una por línea, en el orden de siempre.
        let folder = bench.place("Ñandú y más");
        bench.click(folder, PointerButton::Primary, Modifiers::COMMAND);
        bench.menu(folder, Some("📋 Copiar las rutas"));
        assert_eq!(
            bench.copied.take().unwrap(),
            "/srv/datos/notas.txt\n/srv/datos/Ñandú y más"
        );
        // En el hueco, la carpeta que se ve: ya no hay nada seleccionado.
        bench.menu(RIGHT_GAP, Some(COPY));
        assert_eq!(bench.copied.take().unwrap(), "/srv/datos");
        assert!(bench.view.remote.sel.is_empty());
        bench.menu(LEFT_GAP, Some(COPY));
        assert_eq!(bench.copied.take().unwrap(), "/casa/ana");

        // Las de Windows, sin el prefijo de las que resuelve el sistema.
        for (path, shown) in [
            (r"\\?\C:\Users\ana", r"C:\Users\ana"),
            (r"\\?\UNC\nas\fotos", r"\\nas\fotos"),
            (r"C:\Temp", r"C:\Temp"),
            ("/tmp", "/tmp"),
        ] {
            assert_eq!(plain(Path::new(path)), shown);
        }
    }

    /// Con otro servidor a la izquierda, su consola sale por su conexión y
    /// dice de qué equipo es.
    #[test]
    fn the_server_on_the_left_lends_its_own_connection() {
        let mut bench = Bench::new();
        let id = uuid::Uuid::new_v4();
        let (left, mut cmds) = client("/home/eva");
        let host = PaneHost {
            id,
            name: "copias".into(),
            detail: String::new(),
            protocol: Features::SFTP.protocol,
            favorite: false,
            recent: None,
            tags: vec![],
        };
        bench.view.attach_left(left, host, None);
        bench.settle();
        bench.menu(LEFT_GAP, Some(OPEN));
        let path = "/home/eva".to_string();
        assert_eq!(
            bench.console(Some(&mut cmds)),
            Some(FileRef::Host { id, path })
        );
        assert!(bench.view.requests.console.is_none());
    }
}
