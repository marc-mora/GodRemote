use std::sync::{Arc, Mutex};

use egui::{Event, PointerButton};

use super::*;
use crate::desktop::{DesktopBackend, Framebuffer};
use crate::model::Session;
use crate::old_algorithms::Agreed;
use crate::sftp::{SftpClient, SftpEvent};
use crate::ui::desktop_view::DesktopView;
use crate::ui::follow_view::FollowView;
use crate::ui::sftp_view::{PaneHost, SftpView};

/// Lo que se pinta de verdad con egui, y los textos que quedan en pantalla.
struct Screen {
    ctx: egui::Context,
    texts: Vec<(String, egui::Rect)>,
    time: f64,
}

impl Screen {
    /// Lo que se ve nada más pintarlo.
    fn of(mut paint: impl FnMut(&mut egui::Ui)) -> Self {
        let mut screen = Self {
            ctx: egui::Context::default(),
            texts: vec![],
            time: 0.0,
        };
        screen.settle(&mut paint);
        screen
    }

    fn frame(&mut self, events: Vec<Event>, paint: &mut impl FnMut(&mut egui::Ui)) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| paint(ui));
        output.textures_delta.clear();
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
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

    fn settle(&mut self, paint: &mut impl FnMut(&mut egui::Ui)) {
        for _ in 0..4 {
            self.frame(vec![], paint);
        }
    }

    fn center_of(&self, text: &str) -> egui::Pos2 {
        match self.texts.iter().find(|(t, _)| t == text) {
            Some((_, rect)) => rect.center(),
            None => panic!("no se ve {text:?} entre {:?}", self.texts),
        }
    }

    fn click(&mut self, text: &str, mut paint: impl FnMut(&mut egui::Ui)) {
        let pos = self.center_of(text);
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)], &mut paint);
        self.frame(vec![press(true)], &mut paint);
        self.frame(vec![press(false)], &mut paint);
        self.settle(&mut paint);
    }

    /// Deja el ratón encima hasta que sale lo que se explica de ello.
    fn hover(&mut self, text: &str, mut paint: impl FnMut(&mut egui::Ui)) {
        let pos = self.center_of(text);
        self.frame(vec![Event::PointerMoved(pos)], &mut paint);
        self.time += 5.0;
        self.settle(&mut paint);
    }

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }
}

fn session(name: &str) -> Session {
    Session {
        name: name.into(),
        host: format!("{name}.example"),
        username: "admin".into(),
        ..Session::default()
    }
}

fn tab(session: &Session, kind: TabKind) -> Tab {
    Tab {
        id: 7,
        title: session.name.clone(),
        session: Some(session.clone()),
        kind,
        reconnect: None,
        follows: None,
        unseen: false,
        rang: false,
        renamed: false,
        x_server: false,
        alert: None,
    }
}

/// Lo que cuenta la conexión de una pestaña que no ha podido con `host`.
fn refused_by(host: &Session, remedy: Remedy) -> Notes {
    let notes = Notes::default();
    notes.failed(&Refused::sample(host, remedy).into());
    notes
}

fn terminal(state: ConnState, algorithms: &Notes) -> TabKind {
    let mut term = TerminalView::viewer(80, 24);
    term.state = state;
    term.algorithms = algorithms.clone();
    TabKind::Terminal(Box::new(term))
}

fn closed_terminal(algorithms: &Notes) -> TabKind {
    terminal(
        ConnState::Closed(Some("no ha podido ser".into())),
        algorithms,
    )
}

fn client(closed: bool, algorithms: &Notes) -> SftpClient {
    let (cmd, _) = tokio::sync::mpsc::unbounded_channel();
    let (sender, events) = std::sync::mpsc::channel();
    if closed {
        let error = Some("no ha podido ser".to_string());
        sender.send(SftpEvent::Closed(error)).unwrap();
    }
    SftpClient {
        cmd,
        events,
        algorithms: algorithms.clone(),
    }
}

fn explorer(closed: bool, algorithms: &Notes) -> SftpView {
    let mut view = SftpView::new(client(closed, algorithms));
    view.poll();
    view
}

/// Lo que ofrece una pestaña cerrada por `refused` (la del equipo `of`).
fn agreed(cipher: &str) -> Option<Agreed> {
    Some(Agreed {
        exchange: "curve25519-sha256".into(),
        host_key: "ssh-ed25519".into(),
        cipher: cipher.into(),
        mac: ["hmac-sha2-256".into(), "hmac-sha2-256".into()],
    })
}

fn offered(tree: &Tree, of: &Session, refused: &Session) -> Offer {
    let tab = tab(of, closed_terminal(&refused_by(refused, Remedy::Allow)));
    offer(&tab, tree).unwrap()
}

#[test]
fn the_box_shows_what_the_folder_says_and_keeps_only_what_differs() {
    const BOX: &str = "Permitir algoritmos SSH antiguos";
    let mut own = Some(true);
    let mut screen = Screen::of(|ui| host_ui(ui, &mut own, None));
    if !HAS_OLD_ALGORITHMS {
        // La reforzada no la enseña y deja puesto lo que haya.
        assert!(screen.texts.is_empty(), "{:?}", screen.texts);
        folder_ui_is_hidden();
        assert_eq!(own, Some(true));
        return;
    }
    // Lo que supone se lee sin tocar nada.
    assert!(screen.sees("Para equipos viejos") && screen.sees("Ya no son seguros"));
    // Y al quitarla no queda ni rastro: es lo de fábrica.
    screen.click(BOX, |ui| host_ui(ui, &mut own, None));
    assert_eq!(own, None);
    screen.click(BOX, |ui| host_ui(ui, &mut own, None));
    assert_eq!(own, Some(true));
    // Cuáles son, al pasar el ratón.
    let mut screen = Screen::of(|ui| host_ui(ui, &mut own, None));
    screen.hover(BOX, |ui| host_ui(ui, &mut own, None));
    assert!(
        screen.sees("diffie-hellman-group1-sha1"),
        "{:?}",
        screen.texts
    );
    assert!(screen.sees("3des-cbc") && screen.sees("hmac-sha1"));

    // Con una carpeta que los permite, sale marcada sin que el equipo diga
    // nada, y solo se guarda que él no.
    let folder = ("Switches".to_string(), true);
    let mut own = None;
    let mut screen = Screen::of(|ui| host_ui(ui, &mut own, Some(&folder)));
    assert!(screen.sees("Los permite su carpeta «Switches»."));
    assert_eq!(own, None);
    screen.click(BOX, |ui| host_ui(ui, &mut own, Some(&folder)));
    assert_eq!(own, Some(false));
    assert!(screen.sees("Su carpeta «Switches» los permite, pero aquí no."));
    screen.click(BOX, |ui| host_ui(ui, &mut own, Some(&folder)));
    assert_eq!(own, None);

    // Una que no los permite es como si no dijera nada.
    let folder = ("Switches".to_string(), false);
    let mut own = None;
    let mut screen = Screen::of(|ui| host_ui(ui, &mut own, Some(&folder)));
    assert!(!screen.sees("Switches"), "{:?}", screen.texts);
    screen.click(BOX, |ui| host_ui(ui, &mut own, Some(&folder)));
    assert_eq!(own, Some(true));

    // La de una carpeta va igual, con otro letrero.
    let mut own = None;
    let mut screen = Screen::of(|ui| folder_ui(ui, &mut own, None));
    screen.click("Permitir algoritmos SSH antiguos con estos equipos", |ui| {
        folder_ui(ui, &mut own, None)
    });
    assert_eq!(own, Some(true));
}

fn folder_ui_is_hidden() {
    let screen = Screen::of(|ui| folder_ui(ui, &mut Some(true), None));
    assert!(screen.texts.is_empty(), "{:?}", screen.texts);
}

#[test]
fn only_a_tab_that_could_not_connect_because_of_this_offers_the_button() {
    let mut tree = Tree::default();
    let switch = session("sw-1");
    tree.upsert_session(None, switch.clone());
    let notes = refused_by(&switch, Remedy::Allow);
    let offers = |kind| offer(&tab(&switch, kind), &tree).is_some();

    // Vale para todo lo que se vuelve a conectar desde su pestaña.
    assert!(offers(closed_terminal(&notes)));
    assert!(offers(TabKind::Sftp(Box::new(explorer(true, &notes)))));
    let desktop = |state| {
        let mut view = DesktopView::new(
            DesktopBackend {
                input: tokio::sync::mpsc::unbounded_channel().0,
                events: std::sync::mpsc::channel().1,
                frame: Arc::new(Mutex::new(Framebuffer::new(1, 1))),
            },
            false,
        );
        view.state = state;
        view.algorithms = notes.clone();
        TabKind::Desktop(Box::new(view))
    };
    assert!(offers(desktop(DesktopState::Closed(None))));
    let follow = |stopped| {
        let mut view = FollowView::without_task("/var/log/syslog", "sw-1 · /var/log/syslog");
        view.algorithms = notes.clone();
        if stopped {
            view.stop();
        }
        TabKind::Follow(Box::new(view))
    };
    assert!(offers(follow(true)));

    // No mientras conecta (otra vez) ni con la conexión hecha.
    assert!(!offers(terminal(ConnState::Connecting, &notes)));
    assert!(!offers(terminal(ConnState::Connected, &notes)));
    assert!(!offers(TabKind::Sftp(Box::new(explorer(false, &notes)))));
    assert!(!offers(desktop(DesktopState::Connected)));
    assert!(!offers(follow(false)));

    // Ni si se ha cerrado por otra cosa, o si no lo arreglaría.
    assert!(!offers(closed_terminal(&Notes::default())));
    for remedy in [
        Remedy::Nothing,
        Remedy::OtherEdition { allowed: false },
        Remedy::OtherEdition { allowed: true },
    ] {
        assert!(!offers(closed_terminal(&refused_by(&switch, remedy))));
    }
}

#[test]
fn the_banner_explains_it_and_the_button_allows_them_in_the_host() {
    let mut tree = Tree::default();
    let switch = session("sw-1");
    tree.upsert_session(None, switch.clone());
    let offer = offered(&tree, &switch, &switch);
    let mut clicked = false;
    let mut screen = Screen::of(|ui| clicked |= offer.banner(ui));
    assert!(screen.sees("Este equipo solo admite algoritmos SSH antiguos. Ya no son seguros"));
    screen.click("Permitirlos en este equipo y reconectar", |ui| {
        clicked |= offer.banner(ui)
    });
    assert!(clicked);

    let (before, notes) = (tree.clone(), Notes::default());
    let mut tab = tab(&switch, closed_terminal(&notes));
    offer.allow(&mut tab);
    let of_the_tab = |tree: &Tree, tab: &Tab| tree.old_algorithms(tab.session.as_ref().unwrap());
    assert_eq!(of_the_tab(&tree, &tab), Some(true));
    // El que ha contestado puede ser otro: si su clave no es la suya no se llega
    // a conectar, y la ficha sigue como estaba. También cuando vuelve a
    // contestar el de verdad, que no los necesita.
    notes.failed(&anyhow::anyhow!("la clave ha cambiado"));
    assert!(!keep(&mut tree, &mut tab));
    notes.greeted(&switch, agreed("aes256-ctr"));
    assert!(!keep(&mut tree, &mut tab));
    assert_eq!(tree, before);
    // Si con la clave comprobada han hecho falta, queda en su ficha, no en la
    // pestaña: ahí se puede quitar.
    notes.greeted(&switch, agreed("aes128-cbc"));
    assert!(keep(&mut tree, &mut tab));
    assert_eq!(tree.session(switch.id).unwrap().old_algorithms, Some(true));
    assert!(tab.session.as_ref().unwrap().old_algorithms_here.is_empty());
    assert_eq!(of_the_tab(&tree, &tab), Some(true));
    assert!(!keep(&mut tree, &mut tab), "no hay nada más que guardar");
}

#[test]
fn if_it_is_a_jump_host_it_says_which_one() {
    let mut tree = Tree::default();
    let hop = session("salto-viejo");
    let mut target = session("destino");
    target.jumps = vec![hop.id];
    tree.upsert_session(None, hop.clone());
    tree.upsert_session(None, target.clone());
    let offer = offered(&tree, &target, &hop);
    let paint = |ui: &mut egui::Ui| {
        offer.banner(ui);
    };
    let screen = mask::plain_mode(|| Screen::of(paint));
    assert!(screen.sees("El salto «salto-viejo» solo admite algoritmos SSH antiguos."));
    assert!(screen.sees("Permitirlos en «salto-viejo» y reconectar"));

    // Con el modo presentación, tapado.
    let screen = mask::presenting(|| {
        mask::learn_session(&hop);
        Screen::of(paint)
    });
    assert!(screen.sees("El salto «"), "{:?}", screen.texts);
    assert!(!screen.sees("salto-viejo"), "{:?}", screen.texts);

    // Se permite en el salto; el destino, como estaba.
    let notes = Notes::default();
    let mut tab = tab(&target, closed_terminal(&notes));
    offer.allow(&mut tab);
    notes.greeted(&hop, agreed("aes128-cbc"));
    assert!(keep(&mut tree, &mut tab));
    let path = tree.jump_path(&target).unwrap();
    assert_eq!(path[0].old_algorithms, Some(true));
    assert_eq!(tree.old_algorithms(&target), None);
}

#[test]
fn what_has_no_settings_to_change_is_allowed_only_in_its_tab() {
    let mut tree = Tree::default();
    let rack = tree.add_folder(None, "Rack");
    if let Some(Node::Folder(folder)) = tree.find_mut(rack) {
        folder.inventory = Some(Default::default());
    }
    let mut generated = session("vm-1");
    generated.id = crate::inventory::session_id(rack, "vm-1");
    tree.upsert_session(Some(rack), generated.clone());
    let quick = session("rapida");
    let saved = session("guardado");
    tree.upsert_session(None, saved.clone());

    let mut shared = offered(&tree, &saved, &saved);
    assert_eq!(shared.keep, Keep::Host);
    // (Qué nodos son compartidos lo sabe toda la aplicación, no la prueba.)
    shared.keep = Keep::Shared;
    for (session, offer, keep, why) in [
        (&quick, None, Keep::Unsaved, "no está guardado"),
        (
            &generated,
            None,
            Keep::Generated,
            "la carpeta del inventario",
        ),
        (&saved, Some(shared), Keep::Shared, "duplica el equipo"),
    ] {
        const BUTTON: &str = "Permitirlos solo en esta pestaña y reconectar";
        let offer = offer.unwrap_or_else(|| offered(&tree, session, session));
        assert_eq!(offer.keep, keep);
        let paint = |ui: &mut egui::Ui| {
            offer.banner(ui);
        };
        let mut screen = Screen::of(paint);
        screen.hover(BUTTON, paint);
        assert!(screen.sees(why), "{why}: {:?}", screen.texts);

        let (before, notes) = (tree.clone(), Notes::default());
        let mut tab = tab(session, closed_terminal(&notes));
        offer.allow(&mut tab);
        if keep != Keep::Shared {
            notes.greeted(session, agreed("aes128-cbc"));
        }
        assert!(!super::keep(&mut tree, &mut tab));
        assert_eq!(tree, before);
        assert_eq!(
            tree.old_algorithms(tab.session.as_ref().unwrap()),
            Some(true)
        );
        // Otra pestaña del mismo equipo no lo hereda.
        assert_eq!(tree.old_algorithms(session), None);
    }
}

#[test]
fn the_left_pane_of_an_explorer_offers_it_for_its_own_host() {
    let mut tree = Tree::default();
    let (right, left) = (session("derecha"), session("izquierda"));
    tree.upsert_session(None, right.clone());
    tree.upsert_session(None, left.clone());
    let host = PaneHost {
        id: left.id,
        name: left.name.clone(),
        detail: String::new(),
        protocol: "SFTP",
        favorite: false,
        recent: None,
        tags: vec![],
    };
    let mut view = explorer(false, &Notes::default());
    view.attach_left(client(true, &refused_by(&left, Remedy::Allow)), host, None);
    view.poll();
    let mut tab = tab(&right, TabKind::Sftp(Box::new(view)));
    let offer = offer(&tab, &tree).unwrap();
    // Se reconecta ese panel, no la pestaña.
    assert_eq!((offer.left, offer.hop), (Some(left.id), false));
    let screen = mask::plain_mode(|| {
        Screen::of(|ui| {
            offer.banner(ui);
        })
    });
    assert!(screen.sees("«izquierda» solo admite algoritmos SSH antiguos."));
    assert!(screen.sees("Permitirlos en «izquierda» y reconectar"));
    offer.allow(&mut tab);
    let TabKind::Sftp(view) = &tab.kind else {
        unreachable!()
    };
    view.algorithms()[1].greeted(&left, agreed("aes128-cbc"));
    assert!(keep(&mut tree, &mut tab));
    assert_eq!(tree.old_algorithms(&left), Some(true));
    assert_eq!(tree.old_algorithms(&right), None);
}

#[test]
fn the_badge_is_on_while_an_old_one_is_in_use() {
    const BADGE: &str = "🔓 SSH antiguo";
    let mut host = session("sw-secreto");
    host.old_algorithms = Some(true);
    let notes = Notes::default();
    notes.greeted(&host, agreed("aes128-cbc"));
    if !HAS_OLD_ALGORITHMS {
        assert_eq!(notes.used(), []);
        return;
    }
    let shown = |state, width| {
        let TabKind::Terminal(term) = terminal(state, &notes) else {
            unreachable!()
        };
        let screen = Screen::of(|ui| {
            ui.set_max_width(width);
            terminal_badge(ui, &term);
        });
        let texts = screen.texts.into_iter().map(|(text, _)| text);
        texts.collect::<Vec<_>>()
    };
    assert_eq!(shown(ConnState::Connected, 950.0), [BADGE]);
    // Donde no sobra sitio, sin texto.
    assert_eq!(shown(ConnState::Connected, 400.0), ["🔓"]);
    // La de una conexión que ya no está no dice nada.
    assert!(shown(ConnState::Closed(None), 950.0).is_empty());
    assert!(shown(ConnState::Connecting, 950.0).is_empty());

    // Al pasar el ratón, con qué se ha conectado.
    let paint = |ui: &mut egui::Ui| badge(ui, &notes);
    let hovered = || {
        let mut screen = Screen::of(paint);
        screen.hover(BADGE, paint);
        screen
    };
    let screen = mask::plain_mode(hovered);
    for text in [
        "sw-secreto",
        "Intercambio de claves: curve25519-sha256",
        "Clave de host: ssh-ed25519",
        "Cifrado: aes128-cbc (antiguo)",
        "MAC: hmac-sha2-256",
    ] {
        assert!(screen.sees(text), "{text}: {:?}", screen.texts);
    }
    let screen = mask::presenting(|| {
        mask::learn_session(&host);
        hovered()
    });
    assert!(screen.sees("Cifrado: aes128-cbc (antiguo)"));
    assert!(!screen.sees("sw-secreto"), "{:?}", screen.texts);

    // Con lo de siempre no hay marca, aunque estén permitidos.
    notes.greeted(&host, agreed("aes256-ctr"));
    assert!(shown(ConnState::Connected, 950.0).is_empty());
}
