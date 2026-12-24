use super::*;
use crate::updater::{Failure, Trouble};

const NOW: u64 = 1_800_000_000;

fn status(phase: Phase) -> Status {
    Status {
        version: "0.17.0".into(),
        phase,
        requested: false,
        obstacle: None,
        by_hand: None,
        problem: None,
    }
}

fn failed(trouble: Trouble, installing: bool, retry: Option<u64>) -> Option<Problem> {
    Some(Problem {
        failure: Failure::new(trouble, "os error 13"),
        installing,
        retry,
    })
}

/// La ventana de verdad, pintada con egui: qué textos se ven y qué pasa al
/// pulsarlos.
struct Screen {
    ctx: egui::Context,
    status: Status,
    blocked: bool,
    texts: Vec<(String, egui::Rect)>,
    action: Option<Action>,
}

impl Screen {
    fn new(status: Status) -> Self {
        let mut screen = Self {
            ctx: egui::Context::default(),
            status,
            blocked: false,
            texts: vec![],
            action: None,
        };
        for _ in 0..3 {
            screen.frame(vec![]);
        }
        screen
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let (status, blocked) = (&self.status, self.blocked);
        let mut action = None;
        let mut output = self.ctx.run_ui(input, |ui| {
            action = window_body(ui, status, blocked, NOW);
        });
        output.textures_delta.clear();
        self.action = self.action.or(action);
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

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, text: &str) -> Option<Action> {
        let Some((_, rect)) = self.texts.iter().find(|(t, _)| t == text) else {
            panic!("no se ve {text:?} entre {:?}", self.texts);
        };
        let pos = rect.center();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![egui::Event::PointerMoved(pos)]);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
        self.action.take()
    }
}

#[test]
fn the_status_bar_tells_how_it_goes() {
    let text = |phase| notice(&status(phase)).0;
    assert_eq!(
        text(Phase::Downloading {
            done: 6_703_434,
            total: 15_589_381
        }),
        "Descargando la 0.17.0… 43 %"
    );
    // Aún no se sabe cuánto mide.
    assert_eq!(
        text(Phase::Downloading { done: 0, total: 0 }),
        "Descargando la 0.17.0…"
    );
    assert_eq!(text(Phase::Ready), "⬆ Versión 0.17.0 lista");
    assert_eq!(text(Phase::Publishing), "⬆ Versión 0.17.0, publicándose");
    assert_eq!(text(Phase::Offered), "⬆ Versión 0.17.0 disponible");
    assert_eq!(text(Phase::Elsewhere), "⬆ Versión 0.17.0 disponible");
    assert_eq!(text(Phase::Installed), "⬆ Versión 0.17.0 instalada");

    // Al pasar el ratón, lo que hace falta saber.
    let hint = |status: &Status| notice(status).1;
    assert!(hint(&status(Phase::Ready)).starts_with("Se instala al cerrar GodRemote."));
    // Una copia que no se actualiza sola: el aviso de siempre.
    let mut own = status(Phase::Offered);
    own.obstacle = Some(Obstacle::OwnBuild);
    assert_eq!(hint(&own), "Abre la página de descargas en el navegador");
    let mut bad = status(Phase::Offered);
    bad.problem = failed(Trouble::Damaged, false, None);
    assert_eq!(
        hint(&bad),
        "No se ha podido descargar: el paquete ha llegado incompleto o estropeado."
    );
}

#[test]
fn a_ready_version_can_be_installed_seen_or_skipped() {
    let mut screen = Screen::new(status(Phase::Ready));
    assert!(screen.sees("GodRemote 0.17.0"));
    assert!(screen.sees("Se instala al cerrar GodRemote."));
    assert!(screen.sees("con tus pestañas, menos las de conexiones sin guardar"));
    assert!(screen.sees("ficheros abiertos en el editor"));
    assert_eq!(
        screen.click("Actualizar y volver a abrir"),
        Some(Action::Reopen)
    );
    assert_eq!(screen.click("Ver los cambios"), Some(Action::Changes));
    assert_eq!(screen.click("Saltar esta versión"), Some(Action::Skip));
    // Con otra ventana abierta, el instalador de Windows no puede.
    assert!(!screen.sees("Hay otra ventana"));
    screen.blocked = true;
    screen.frame(vec![]);
    assert!(screen.sees("Hay otra ventana de GodRemote abierta."));
}

#[test]
fn a_download_is_seen_and_can_be_stopped() {
    let mut screen = Screen::new(status(Phase::Downloading {
        done: 6 << 20,
        total: 12 << 20,
    }));
    assert!(screen.sees("6.0 MB / 12.0 MB"), "{:?}", screen.texts);
    assert!(!screen.sees("Actualizar y volver a abrir"));
    assert_eq!(screen.click("Parar"), Some(Action::Stop));
}

#[test]
fn what_goes_wrong_is_told_and_can_be_tried_again() {
    let mut offered = status(Phase::Offered);
    let mut screen = Screen::new(offered.clone());
    assert_eq!(
        screen.click("Descargar y actualizar"),
        Some(Action::Download)
    );

    offered.problem = failed(Trouble::Full, false, Some(NOW + 900));
    let mut screen = Screen::new(offered.clone());
    assert!(screen.sees("No se ha podido descargar: no queda sitio en el disco."));
    assert!(screen.sees("Detalle: os error 13"));
    assert!(screen.sees("Se vuelve a intentar "), "{:?}", screen.texts);
    assert_eq!(screen.click("Volver a intentarlo"), Some(Action::Download));
    assert_eq!(
        screen.click("Abrir la página de descargas"),
        Some(Action::Downloads)
    );

    offered.problem = failed(Trouble::Program, true, None);
    let screen = Screen::new(offered);
    assert!(screen.sees("No se ha podido instalar: el programa nuevo no funciona"));
    assert!(screen.sees("GodRemote sigue como estaba"));

    // Falló una vez, y está lista para la siguiente.
    let mut ready = status(Phase::Ready);
    ready.problem = failed(Trouble::Folder, true, None);
    let screen = Screen::new(ready);
    assert!(screen.sees("No se ha podido instalar: el sistema no ha dejado"));
    assert!(screen.sees("Actualizar y volver a abrir"));
}

#[test]
fn what_the_user_has_to_finish_is_explained() {
    let mut deb = status(Phase::Ready);
    deb.by_hand = Some(ByHand::Administrator);
    let mut screen = Screen::new(deb);
    assert!(screen.sees("permisos de administrador"));
    assert!(!screen.sees("Actualizar y volver a abrir"));
    assert_eq!(screen.click("Abrir un terminal"), Some(Action::Terminal));
    for (why, text) in [
        (ByHand::Translocated, "una copia temporal"),
        (ByHand::Volume, "desde una imagen de disco"),
        (ByHand::ReadOnly, "no deja que GodRemote se cambie"),
    ] {
        let mut app = status(Phase::Ready);
        app.by_hand = Some(why);
        let mut screen = Screen::new(app);
        assert!(screen.sees(text), "{why:?}: {:?}", screen.texts);
        assert!(screen.sees("arrástralo a Aplicaciones"));
        assert_eq!(
            screen.click("Abrir la imagen de disco"),
            Some(Action::Image)
        );
    }
}

#[test]
fn what_is_already_being_installed_cannot_be_skipped() {
    for phase in [Phase::Installing, Phase::Installed] {
        let screen = Screen::new(status(phase));
        assert!(!screen.sees("Saltar esta versión"), "{phase:?}");
        assert!(screen.sees("Ver los cambios"));
    }
    let mut screen = Screen::new(status(Phase::Installed));
    assert_eq!(
        screen.click("Cerrar y volver a abrir"),
        Some(Action::Reopen)
    );
}

#[test]
fn the_window_only_opens_by_itself_to_tell_what_went_wrong() {
    // Otra versión, que no se ha intentado; o la misma, que ya se prepara.
    for phase in [
        Phase::Offered,
        Phase::Downloading { done: 0, total: 0 },
        Phase::Ready,
    ] {
        assert!(!to_tell(&status(phase)), "{phase:?}");
    }
    let mut offline = status(Phase::Offered);
    offline.problem = failed(Trouble::Cut, false, None);
    assert!(!to_tell(&offline), "no es de instalarla");
    let mut back = status(Phase::Ready);
    back.problem = failed(Trouble::Crashed, true, None);
    assert!(to_tell(&back));
    assert!(
        to_tell(&status(Phase::Installing)),
        "espera a que se cierre"
    );
}

#[test]
fn a_cancelled_exit_forgets_about_reopening() {
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    // Nadie lo ha pedido.
    assert_eq!(still_leaving(None, true, start), None);
    // Se cierra enseguida, o pregunta algo un buen rato.
    assert_eq!(
        still_leaving(Some(start), false, after(40)),
        Some(start),
        "aún puede estar cerrándose"
    );
    let asking = still_leaving(Some(start), true, after(60_000));
    assert_eq!(asking, Some(after(60_000)));
    // Se guarda lo que había sin guardar, y vuelve a pedirse el cierre.
    assert!(still_leaving(asking, false, after(60_500)).is_some());
    // Se ha cancelado: al cerrarla más tarde, no se vuelve a abrir.
    assert_eq!(still_leaving(asking, false, after(64_000)), None);
}

/// En el panel de actividad, «Ha terminado» es que ha llegado entera.
#[test]
fn a_download_that_is_stopped_says_so_in_the_activity_panel() {
    let downloading = status(Phase::Downloading {
        done: 12 << 20,
        total: 27 << 20,
    });
    let row = activity_row(Some(&downloading), None).unwrap();
    assert!(row.how.is_running() && row.can_stop);
    // Parada, o saltada mientras se bajaba.
    for now in [Some(status(Phase::Offered)), None] {
        let stopped = activity_row(now.as_ref(), Some(row.clone())).unwrap();
        assert_eq!(stopped.how, crate::activity::How::Done);
        assert_eq!(stopped.detail, "Parado");
        assert_eq!((stopped.progress, stopped.can_stop), (row.progress, false));
        // Y así se queda, hasta que se vuelva a bajar.
        let later = activity_row(now.as_ref(), Some(stopped.clone()));
        assert_eq!(later.as_ref(), Some(&stopped));
        let again = activity_row(Some(&downloading), later).unwrap();
        assert!(again.how.is_running() && again.detail.is_empty());
    }
    // Ha llegado, ha fallado o aún se está publicando: de eso no queda fila.
    let mut failure = status(Phase::Offered);
    failure.problem = failed(Trouble::Cut, false, Some(NOW + 900));
    for other in [status(Phase::Ready), failure, status(Phase::Publishing)] {
        assert_eq!(activity_row(Some(&other), Some(row.clone())), None);
    }
    assert!(arrived(&status(Phase::Ready)) && !arrived(&status(Phase::Offered)));
}

#[test]
fn a_window_that_takes_long_to_close_comes_back_too() {
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let mut leaving = Leaving {
        at: Some(start),
        closing: false,
    };
    // Se cierra en el fotograma siguiente, pero hasta acabar espera a los
    // navegadores de las conexiones temporales.
    leaving.frame(false, true, after(40));
    assert!(leaving.left(false, after(4_200)));
    // Antes tenía algo que preguntar: el cierre se cancela y, si se contesta
    // que no, al cerrarla más tarde no se vuelve a abrir.
    leaving.frame(true, false, after(60));
    leaving.frame(false, false, after(5_000));
    leaving.frame(false, true, after(20_000));
    assert!(!leaving.left(false, after(20_010)));
}

#[test]
fn the_command_for_a_deb_is_ready_to_run() {
    let path = std::env::temp_dir().join("una carpeta").join("l'app.deb");
    let command = deb_command(&path).unwrap();
    let quoted = crate::sftp::compare::shell_quote(path.to_str().unwrap());
    assert_eq!(command, format!("sudo apt install {quoted}"));
    assert!(!command.contains(['\n', '\r']), "sin ejecutar");
    assert!(command.contains(r"l'\''app.deb"));
    // Una ruta con un salto de línea ejecutaría algo por su cuenta.
    assert_eq!(deb_command(&std::env::temp_dir().join("a\nb.deb")), None);
}
