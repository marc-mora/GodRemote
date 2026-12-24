//! Lo que se pide desde dentro de un terminal y tiene que hacer la
//! aplicación: abrir un enlace (con un clic o desde el menú), otra consola,
//! el explorador SFTP de su equipo o su navegador.
//!
//! El terminal solo deja la petición. Se recogen aquí las de todas las
//! pestañas, en un único sitio: da igual que el terminal esté a solas, en el
//! mosaico o en su propia ventana.
//!
//! Por dónde sale cada enlace lo decide [`crate::links`]; aquí se le cuenta
//! de qué equipo es y qué túneles tiene, y se abre con lo que diga.

use uuid::Uuid;

use super::{App, Tab, TabKind};
use crate::links::{self, Route};
use crate::model::{Session, Tunnel};
use crate::ssh::SshHandle;
use crate::terminal::LinkRequest;
use crate::trf;
use crate::tunnel_manager::RunState;
use crate::tunnels::TunnelStatus;

/// Lo que se ha pedido desde el terminal de una pestaña.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    /// La pestaña (no su posición: puede cambiar mientras se atiende).
    tab: u64,
    sftp: bool,
    browser: bool,
    console: bool,
    links: Vec<LinkRequest>,
}

/// Recoge lo pedido en los terminales, estén donde estén.
fn collect(tabs: &mut [Tab]) -> Vec<Asked> {
    let ask = |tab: &mut Tab| {
        let TabKind::Terminal(term) = &mut tab.kind else {
            return None;
        };
        let asked = Asked {
            tab: tab.id,
            sftp: term.take_sftp_request(),
            browser: term.take_browser_request(),
            console: term.take_console_request(),
            links: term.take_link_requests(),
        };
        let any = asked.sftp || asked.browser || asked.console || !asked.links.is_empty();
        any.then_some(asked)
    };
    tabs.iter_mut().filter_map(ask).collect()
}

/// La pestaña es un terminal que va por una conexión SSH viva (los locales,
/// los de puerto serie y los de Telnet no la tienen).
fn has_ssh(tab: &Tab) -> bool {
    match &tab.kind {
        TabKind::Terminal(term) => {
            term.carrier().is_some() && tab.session.as_ref().is_some_and(|s| s.protocol.is_ssh())
        }
        _ => false,
    }
}

/// Los túneles activos de la pestaña, si es un terminal de ese equipo.
fn tab_tunnels(tab: &Tab, session: Uuid) -> Vec<&Tunnel> {
    match (&tab.kind, &tab.session) {
        (TabKind::Terminal(term), Some(s)) if s.id == session && term.is_connected() => term
            .tunnels_of(&s.tunnels)
            .filter(|(_, status)| **status == Some(TunnelStatus::Active))
            .map(|(tunnel, _)| tunnel)
            .collect(),
        _ => vec![],
    }
}

/// Lo que se dice de una dirección del propio servidor al pasar el ratón por
/// ella: por dónde se abrirá. (Nada si es con el navegador del sistema, como
/// las demás.)
fn note(route: &Route, url: &str, host: &str) -> String {
    let nombre = crate::mask::names(host);
    match route {
        Route::System => String::new(),
        Route::Server(_) => trf!(
            "Se abre en el navegador que sale por «{nombre}»: es el localhost de ese equipo",
            nombre
        ),
        Route::Tunnel(same) if same == url => trf!(
            "Se abre por el túnel que ya tienes hacia ese puerto de «{nombre}»",
            nombre
        ),
        Route::Tunnel(other) => trf!(
            "Se abre como {url}, por el túnel que ya tienes hacia ese puerto de «{nombre}»",
            url = crate::mask::names(other),
            nombre
        ),
    }
}

impl App {
    /// Atiende lo que se ha pedido en los terminales desde el fotograma
    /// anterior.
    pub(super) fn serve_terminals(&mut self, ctx: &egui::Context) {
        for asked in collect(&mut self.tabs) {
            if asked.sftp
                && let Some(index) = self.tab_index(asked.tab)
            {
                let before = self.tabs.len();
                self.open_sftp_from_tab(index);
                if self.tabs.len() > before && self.detach.has(asked.tab) {
                    self.detach.raise_main();
                }
            }
            if asked.browser
                && let Some(index) = self.tab_index(asked.tab)
            {
                self.open_browser_from_tab(index);
            }
            if asked.console
                && let Some(index) = self.tab_index(asked.tab)
            {
                self.open_console_from_tab(index);
            }
            for link in asked.links {
                self.open_link(asked.tab, link);
            }
        }
        self.explain_own_links(ctx);
    }

    /// Abre un enlace del terminal de una pestaña por donde toque.
    fn open_link(&mut self, tab: u64, link: LinkRequest) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab) else {
            return;
        };
        let route = if link.by_server {
            Route::Server(link.url.clone())
        } else {
            self.link_route(tab, &link.url)
        };
        match (route, &tab.kind, &tab.session) {
            (Route::Server(url), TabKind::Terminal(term), Some(session)) => {
                let handle = term.carrier();
                let (session, id) = (session.clone(), tab.id);
                self.start_browser(session, handle, Some(id), Some(url));
            }
            (Route::Tunnel(url), ..) => {
                self.open_with_system(&url);
            }
            _ => {
                self.open_with_system(&link.url);
            }
        }
    }

    /// Abre un puerto que publica un contenedor de ese equipo (`None`: esta
    /// máquina). Sea cual sea la dirección, es del propio equipo: sale por
    /// él.
    pub(super) fn open_host_port(
        &mut self,
        session: Option<Session>,
        handle: Option<SshHandle>,
        url: String,
    ) {
        let Some(session) = session else {
            self.open_with_system(&url);
            return;
        };
        match links::route(&url, true, self.active_tunnels(session.id)) {
            Route::Tunnel(url) => {
                self.open_with_system(&url);
            }
            _ => {
                let handle = handle.filter(|handle| !handle.is_closed());
                self.start_browser(session, handle, None, Some(url));
            }
        }
    }

    /// Abre una dirección con el navegador del sistema. Si no se puede, lo
    /// dice y devuelve `false`.
    pub(super) fn open_with_system(&mut self, url: &str) -> bool {
        match crate::paths::open_url(url) {
            Ok(()) => true,
            Err(e) => {
                self.notify(trf!("No se pudo abrir el enlace: {e}", e), true);
                false
            }
        }
    }

    /// Por dónde se abre una dirección del terminal de esa pestaña.
    fn link_route(&self, tab: &Tab, url: &str) -> Route {
        match &tab.session {
            Some(session) if has_ssh(tab) => {
                links::route(url, true, self.active_tunnels(session.id))
            }
            _ => links::route(url, false, []),
        }
    }

    /// Los túneles de ese equipo que están activos: los que lleva cualquiera
    /// de sus terminales y los del gestor de túneles.
    fn active_tunnels(&self, session: Uuid) -> impl Iterator<Item = &Tunnel> {
        let running = move |id: Uuid| {
            let run = self.tunnel_runs.get(&id);
            run.is_some_and(|run| run.running.state == RunState::Active)
        };
        let managed = self.tunnel_store.tunnels.iter();
        self.tabs
            .iter()
            .flat_map(move |tab| tab_tunnels(tab, session))
            .chain(
                managed
                    .filter(move |saved| saved.session == Some(session) && running(saved.id))
                    .map(|saved| &saved.tunnel),
            )
    }

    /// Con el ratón sobre una dirección del propio servidor, el terminal
    /// pregunta por dónde se abriría, para decirlo.
    fn explain_own_links(&mut self, ctx: &egui::Context) {
        for index in 0..self.tabs.len() {
            let TabKind::Terminal(term) = &mut self.tabs[index].kind else {
                continue;
            };
            let Some(url) = term.take_own_link() else {
                continue;
            };
            let tab = &self.tabs[index];
            let host = tab.session.as_ref().map(|s| s.display_name());
            let text = note(&self.link_route(tab, &url), &url, &host.unwrap_or_default());
            if let TabKind::Terminal(term) = &mut self.tabs[index].kind
                && term.set_link_note(url, text)
            {
                ctx.request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::{
        Event, Modifiers, PointerButton, Pos2, RawInput, Rect, UiBuilder, ViewportId, pos2, vec2,
    };

    use super::*;
    use crate::model::{Protocol, TunnelKind};
    use crate::terminal::{ConnState, TermBackend, TermEvent, TerminalView};

    fn tab(id: u64, session: Option<Session>, view: TerminalView) -> Tab {
        Tab {
            id,
            title: "una".into(),
            session,
            kind: TabKind::Terminal(Box::new(view)),
            reconnect: None,
            follows: None,
            unseen: false,
            rang: false,
            renamed: false,
            x_server: false,
            alert: None,
        }
    }

    fn terminal(text: &str) -> TerminalView {
        let mut view = TerminalView::viewer(40, 10);
        view.viewer_feed(text.as_bytes());
        view
    }

    fn view(tab: &mut Tab) -> &mut TerminalView {
        match &mut tab.kind {
            TabKind::Terminal(view) => view,
            _ => panic!("no es un terminal"),
        }
    }

    /// Las dos ventanas en las que puede estar un terminal: la principal,
    /// con dos en mosaico, y la de una pestaña suelta.
    struct Windows {
        ctx: egui::Context,
        time: f64,
        tabs: [Tab; 3],
    }

    const HALF: Rect = Rect {
        min: Pos2::ZERO,
        max: pos2(440.0, 400.0),
    };

    impl Windows {
        fn loose() -> ViewportId {
            ViewportId::from_hash_of("suelta")
        }

        /// Un fotograma de esa ventana, `wait` segundos después del anterior.
        fn frame(&mut self, window: ViewportId, wait: f64, events: Vec<Event>) {
            self.time += wait;
            let input = RawInput {
                viewport_id: window,
                viewports: [(window, Default::default())].into_iter().collect(),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 400.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let [one, two, three] = &mut self.tabs;
            let mut shown = if window == Self::loose() {
                vec![(three, HALF)]
            } else {
                vec![(one, HALF), (two, HALF.translate(vec2(450.0, 0.0)))]
            };
            let mut output = self.ctx.run_ui(input, |ui| {
                for (tab, rect) in &mut shown {
                    let place = UiBuilder::new().id_salt(tab.id).max_rect(*rect);
                    ui.scope_builder(place, |ui| view(tab).ui(ui));
                }
            });
            output.textures_delta.clear();
        }

        /// Un clic suelto, y lo que se recoge cuando ya no puede ser doble.
        fn click(&mut self, window: ViewportId, pos: Pos2) -> Vec<Asked> {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(window, 2.0, vec![Event::PointerMoved(pos)]);
            self.frame(window, 0.01, vec![button(true)]);
            self.frame(window, 0.01, vec![button(false)]);
            assert_eq!(collect(&mut self.tabs), []);
            self.frame(window, 0.5, vec![]);
            collect(&mut self.tabs)
        }
    }

    /// Un clic en un enlace se recoge igual en el mosaico, en cualquiera de
    /// sus huecos, y en la ventana de una pestaña suelta; y lo del menú, que
    /// en el mosaico se perdía, también.
    #[test]
    fn whatever_is_asked_in_any_terminal_is_collected() {
        let mut windows = Windows {
            ctx: Default::default(),
            time: 0.0,
            tabs: [
                tab(7, None, terminal("http://uno.example/a")),
                tab(8, None, terminal("http://dos.example/b")),
                tab(9, None, terminal("http://tres.example/c")),
            ],
        };
        let link = |tab: u64, url: &str| Asked {
            tab,
            sftp: false,
            browser: false,
            console: false,
            links: vec![LinkRequest {
                url: url.into(),
                by_server: false,
            }],
        };
        let (left, right) = (pos2(60.0, 12.0), pos2(510.0, 12.0));
        assert_eq!(
            windows.click(ViewportId::ROOT, left),
            [link(7, "http://uno.example/a")]
        );
        assert_eq!(
            windows.click(ViewportId::ROOT, right),
            [link(8, "http://dos.example/b")]
        );
        // Lo de una ventana suelta lo atiende la principal, que hay que
        // despertar.
        for _ in 0..4 {
            windows.frame(ViewportId::ROOT, 1.0, vec![]);
        }
        let ctx = windows.ctx.clone();
        assert!(!ctx.has_requested_repaint_for(&ViewportId::ROOT));
        assert_eq!(
            windows.click(Windows::loose(), left),
            [link(9, "http://tres.example/c")]
        );
        assert!(ctx.has_requested_repaint_for(&ViewportId::ROOT));

        view(&mut windows.tabs[1]).ask_from_menu();
        let from_menu = Asked {
            tab: 8,
            sftp: true,
            browser: true,
            console: true,
            links: vec![],
        };
        assert_eq!(collect(&mut windows.tabs), [from_menu]);
        // Y cada cosa, una vez.
        assert_eq!(collect(&mut windows.tabs), []);
    }

    /// Los terminales que no son de un equipo SSH conectado no tienen por
    /// dónde salir: lo suyo va siempre al navegador del sistema.
    #[test]
    fn only_a_connected_ssh_terminal_can_go_through_its_host() {
        let of = |protocol| {
            Some(Session {
                protocol,
                ..Default::default()
            })
        };
        for session in [
            None,
            of(Protocol::Telnet),
            of(Protocol::Serial),
            of(Protocol::Ssh),
        ] {
            let mut view = terminal("");
            assert!(!has_ssh(&tab(1, session.clone(), view)));
            // (Sin una conexión SSH detrás, da igual que diga que lo está.)
            view = terminal("");
            view.state = ConnState::Connected;
            assert!(!has_ssh(&tab(1, session, view)));
        }
    }

    #[test]
    fn only_the_active_tunnels_of_that_host_count() {
        let tunnel = |port| Tunnel {
            kind: TunnelKind::Local,
            listen_port: port,
            target_host: "localhost".into(),
            target_port: port,
            ..Default::default()
        };
        let session = Session {
            tunnels: vec![tunnel(3000), tunnel(4000), tunnel(5000)],
            ..Default::default()
        };
        let mut view = terminal("");
        view.state = ConnState::Connected;
        view.tunnels = vec![
            Some(TunnelStatus::Failed("ocupado".into())),
            Some(TunnelStatus::Active),
            None,
        ];
        let mut tab = tab(1, Some(session.clone()), view);
        assert_eq!(tab_tunnels(&tab, session.id), [&session.tunnels[1]]);
        assert!(tab_tunnels(&tab, Uuid::new_v4()).is_empty());

        // Una consola que se suma a una conexión abierta antes de cambiar la
        // ficha: los que hay son los de aquella, no los que dice ahora.
        let (cmd, _) = tokio::sync::mpsc::unbounded_channel();
        let (sender, events) = std::sync::mpsc::channel();
        let (old, off) = (tunnel(8080), TunnelStatus::Failed("ocupado".into()));
        let running = vec![(tunnel(9000), off), (old.clone(), TunnelStatus::Active)];
        for event in [TermEvent::Tunnels(running), TermEvent::Connected(None)] {
            sender.send(event).unwrap();
        }
        let mut joined = TerminalView::new(TermBackend { cmd, events });
        joined.poll();
        tab.kind = TabKind::Terminal(Box::new(joined));
        assert_eq!(tab_tunnels(&tab, session.id), [&old]);

        // Con la conexión caída, sus túneles ya no llevan a ninguna parte.
        if let TabKind::Terminal(view) = &mut tab.kind {
            view.state = ConnState::Closed(None);
        }
        assert!(tab_tunnels(&tab, session.id).is_empty());
    }

    /// Al pasar el ratón se dice por qué equipo sale (con su nombre tapado
    /// en el modo presentación) o por qué túnel; y nada si no hace falta.
    #[test]
    fn the_legend_says_which_way_it_goes() {
        const URL: &str = "http://localhost:3000/";
        let say = |route| note(&route, URL, "web-enlaces");
        crate::mask::plain_mode(|| {
            assert_eq!(say(Route::System), "");
            assert!(say(Route::Server(URL.into())).contains("«web-enlaces»"));
            let same = say(Route::Tunnel(URL.into()));
            assert!(same.contains("«web-enlaces»") && !same.contains("http"));
            let other = say(Route::Tunnel("http://localhost:13000/".into()));
            assert!(other.contains("http://localhost:13000/"), "{other}");
        });
        crate::mask::presenting(|| {
            crate::mask::learn(&[(crate::mask::Kind::Host, "web-enlaces".into())]);
            let shown = say(Route::Server(URL.into()));
            assert!(!shown.contains("web-enlaces"), "{shown}");
        });
    }
}
