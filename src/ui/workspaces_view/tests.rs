//! Pruebas de las ventanas de los espacios de trabajo, pintándolas de
//! verdad con egui: se leen los textos que quedan en pantalla y se pulsa
//! sobre ellos.

use super::*;

/// Lo que se pinta en cada fotograma.
trait Scene {
    /// `ui` es el fondo de la ventana (donde la aplicación pinta las
    /// pestañas).
    fn show(&mut self, ui: &mut egui::Ui);
}

struct Harness<S: Scene> {
    ctx: egui::Context,
    scene: S,
    /// Textos pintados en el último fotograma y dónde.
    texts: Vec<(String, egui::Rect)>,
    time: f64,
}

impl<S: Scene> Harness<S> {
    fn new(scene: S) -> Self {
        let mut h = Self {
            ctx: egui::Context::default(),
            scene,
            texts: vec![],
            time: 0.0,
        };
        h.settle();
        h
    }

    fn frame_with(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 900.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let scene = &mut self.scene;
        let mut output = self.ctx.run_ui(input, |ui| scene.show(ui));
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

    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame_with(vec![]);
        }
    }

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }

    fn all_texts(&self) -> Vec<&str> {
        self.texts.iter().map(|(t, _)| t.as_str()).collect()
    }

    /// Dónde está pintado un texto (el `n`-ésimo de arriba abajo, si sale
    /// varias veces): el que coincide entero o, si no, uno que lo contenga.
    fn rect_of(&self, text: &str, n: usize) -> egui::Rect {
        let mut found: Vec<egui::Rect> = self
            .texts
            .iter()
            .filter(|(t, _)| t == text)
            .map(|(_, r)| *r)
            .collect();
        if found.is_empty() {
            found = self
                .texts
                .iter()
                .filter(|(t, _)| t.contains(text))
                .map(|(_, r)| *r)
                .collect();
        }
        found.sort_by(|a, b| a.top().total_cmp(&b.top()));
        match found.get(n) {
            Some(rect) => *rect,
            None => panic!("no se ve {text:?} (n.º {n}) entre {:?}", self.all_texts()),
        }
    }

    fn click_nth(&mut self, text: &str, n: usize) {
        let pos = self.rect_of(text, n).center();
        self.time += 1.0;
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame_with(vec![egui::Event::PointerMoved(pos)]);
        self.frame_with(vec![press(true)]);
        self.frame_with(vec![press(false)]);
        self.settle();
    }

    fn click(&mut self, text: &str) {
        self.click_nth(text, 0);
    }

    fn key(&mut self, key: egui::Key) {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame_with(vec![event(true)]);
        self.frame_with(vec![event(false)]);
        self.settle();
    }

    fn type_text(&mut self, text: &str) {
        self.frame_with(vec![egui::Event::Text(text.to_string())]);
        self.settle();
    }
}

// --- La ventana de gestión ---------------------------------------------------

struct Manager {
    window: ManagerWindow,
    rows: Vec<Row>,
    store: WorkspaceStore,
    startup: Option<Uuid>,
    report: Option<String>,
    requests: Vec<ManagerRequest>,
    open: bool,
}

impl Scene for Manager {
    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = &ui.ctx().clone();
        let (open, mut requests) = self.window.show(
            ctx,
            &self.rows,
            self.startup,
            &self.store,
            None,
            self.report.as_deref(),
        );
        self.open &= open;
        self.requests.append(&mut requests);
    }
}

fn row(workspace: &Workspace, tabs: &[&str], missing: usize) -> Row {
    Row {
        id: workspace.id,
        name: workspace.name.clone(),
        shown: shown_name(workspace),
        summary: format!("{} pestañas", tabs.len()),
        tabs: tabs.iter().map(|t| t.to_string()).collect(),
        missing,
    }
}

fn manager() -> (Harness<Manager>, Uuid, Uuid) {
    let guardia = Workspace::new("Guardia");
    let desarrollo = Workspace::new("Desarrollo");
    let mut store = WorkspaceStore::default();
    store.upsert(guardia.clone());
    store.upsert(desarrollo.clone());
    let h = Harness::new(Manager {
        window: ManagerWindow::default(),
        rows: vec![
            row(&guardia, &["web-01", "db-01"], 0),
            row(&desarrollo, &["pruebas"], 1),
        ],
        store,
        startup: Some(guardia.id),
        report: None,
        requests: vec![],
        open: true,
    });
    (h, guardia.id, desarrollo.id)
}

#[test]
fn the_manager_lists_opens_reorders_and_picks_the_startup_one() {
    let (mut h, guardia, desarrollo) = manager();
    assert!(h.sees("Espacios de trabajo"));
    assert!(h.sees("Guardia") && h.sees("Desarrollo"));
    assert!(h.sees("2 pestañas") && h.sees("1 pestañas"));
    // Lo que se saltará se dice ya aquí.
    assert!(h.sees("1 pestaña es de un equipo que ya no existe"));

    h.click_nth("▶ Abrir", 1);
    assert!(matches!(h.scene.requests[..], [ManagerRequest::Open(id)] if id == desarrollo));
    h.scene.requests.clear();

    // El primero no sube y el último no baja.
    h.click_nth("⬆", 0);
    h.click_nth("⬇", 1);
    assert!(h.scene.requests.is_empty(), "{:?}", h.scene.requests);
    h.click_nth("⬇", 0);
    h.click_nth("⬆", 1);
    assert!(matches!(
        h.scene.requests[..],
        [ManagerRequest::Move(a, 1), ManagerRequest::Move(b, -1)] if a == guardia && b == desarrollo
    ));
    h.scene.requests.clear();

    // Abrir al arrancar: se elige uno (y se quita el otro), o ninguno.
    h.click_nth("Abrir este espacio al arrancar", 1);
    assert!(matches!(
        h.scene.requests[..],
        [ManagerRequest::Startup(Some(id))] if id == desarrollo
    ));
    h.scene.requests.clear();
    h.click_nth("Abrir este espacio al arrancar", 0);
    assert!(matches!(
        h.scene.requests[..],
        [ManagerRequest::Startup(None)]
    ));
    h.scene.requests.clear();

    h.click_nth("⟳ Actualizar con lo abierto ahora", 0);
    h.click("Guardar lo abierto como espacio nuevo");
    assert!(matches!(
        h.scene.requests[..],
        [ManagerRequest::Update(id), ManagerRequest::New] if id == guardia
    ));
    h.scene.requests.clear();

    // El último aviso al abrir queda a la vista.
    h.scene.report = Some("«web-01»: el equipo ya no existe".into());
    h.settle();
    assert!(h.sees("Al abrir el último"));

    // Se cierra con su aspa.
    assert!(h.scene.open);
}

#[test]
fn the_manager_names_each_kind_of_tab() {
    let line = |kind: &str, gone: bool| tab_line(kind, "web-01".into(), gone);
    assert_eq!(line("terminal", false), "web-01");
    assert_eq!(line("sftp", false), "web-01 (SFTP)");
    // Una pestaña FTP es FTP, no SFTP.
    assert_eq!(line("ftp", false), "web-01 (FTP)");
    assert_eq!(line("escritorio", false), "web-01 (escritorio remoto)");
    assert_eq!(line("seguir", false), "web-01 (fichero seguido)");
    assert_eq!(line("ftp", true), "web-01 (ya no existe)");
    // Lo que guarde una versión futura se enseña tal cual.
    assert_eq!(line("pizarra", false), "web-01 (pizarra)");
}

/// El gestor, con la pregunta de una conexión encima.
struct Covered(Manager);

impl Scene for Covered {
    fn show(&mut self, ui: &mut egui::Ui) {
        self.0.show(ui);
        egui::Modal::new(egui::Id::unique("question")).show(ui.ctx(), |ui| ui.label("¿Seguir?"));
    }
}

/// Cancelar la pregunta de encima no deja a medias el nombre que se escribía.
#[test]
fn escape_is_for_the_question_on_top() {
    let (mut h, _, _) = manager();
    h.click_nth("✏ Renombrar", 0);
    let mut h = Harness::new(Covered(h.scene));
    h.key(egui::Key::Escape);
    assert!(h.scene.0.window.renaming.is_some());
    let mut h = Harness::new(h.scene.0);
    h.key(egui::Key::Escape);
    assert!(h.scene.window.renaming.is_none());
}

#[test]
fn renaming_and_deleting_ask_before_doing_anything() {
    let (mut h, guardia, desarrollo) = manager();

    // Renombrar: el nombre de otro no vale; Escape lo deja como estaba.
    h.click_nth("✏ Renombrar", 0);
    h.key(egui::Key::End);
    for _ in 0.."Guardia".len() {
        h.key(egui::Key::Backspace);
    }
    h.type_text("desarrollo");
    h.key(egui::Key::Enter);
    assert!(h.scene.requests.is_empty(), "{:?}", h.scene.requests);
    assert!(h.sees("Ya hay un espacio de trabajo con ese nombre"));
    h.key(egui::Key::Escape);
    assert!(!h.sees("Ya hay un espacio de trabajo con ese nombre"));
    assert!(h.scene.requests.is_empty());

    h.click_nth("✏ Renombrar", 0);
    h.key(egui::Key::End);
    for _ in 0.."Guardia".len() {
        h.key(egui::Key::Backspace);
    }
    h.type_text("Noche");
    h.key(egui::Key::Enter);
    assert!(matches!(
        &h.scene.requests[..],
        [ManagerRequest::Rename(id, name)] if *id == guardia && name == "Noche"
    ));
    h.scene.requests.clear();

    // Borrar pregunta antes.
    h.click_nth("🗑 Borrar", 1);
    assert!(h.scene.requests.is_empty());
    assert!(h.sees("¿Borrar «Desarrollo»?"));
    h.click("Cancelar");
    assert!(!h.sees("¿Borrar «Desarrollo»?") && h.scene.requests.is_empty());
    h.click_nth("🗑 Borrar", 1);
    h.click("Borrar");
    assert!(matches!(h.scene.requests[..], [ManagerRequest::Delete(id)] if id == desarrollo));
}

// --- Guardar lo abierto ------------------------------------------------------

struct Save {
    dialog: SaveDialog,
    context: SaveContext,
    store: WorkspaceStore,
    saved: Vec<SaveRequest>,
    cancelled: bool,
}

impl Scene for Save {
    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = &ui.ctx().clone();
        if self.cancelled {
            return;
        }
        match self.dialog.show(ctx, &self.context, &self.store) {
            SaveOutcome::Open => {}
            SaveOutcome::Cancelled => self.cancelled = true,
            SaveOutcome::Save(request) => self.saved.push(request),
        }
    }
}

fn save_dialog(context: SaveContext) -> (Harness<Save>, Uuid) {
    let mut store = WorkspaceStore::default();
    let guardia = Workspace::new("Guardia");
    store.upsert(guardia.clone());
    let h = Harness::new(Save {
        dialog: SaveDialog {
            over: None,
            name: String::new(),
            tunnels: true,
            panels: true,
            error: None,
        },
        context,
        store,
        saved: vec![],
        cancelled: false,
    });
    (h, guardia.id)
}

fn what_is_open() -> SaveContext {
    SaveContext {
        tabs: vec!["web-01".into(), "db-01".into(), "Terminal local".into()],
        active: Some("db-01".into()),
        mosaic: Some("web-01, db-01 (2 columnas)".into()),
        unsaved: vec![("nginx".into(), "contenedor: no se puede reabrir")],
        tunnels: vec!["Túnel a la base de datos".into()],
        panel: Some("Producción".into()),
    }
}

#[test]
fn saving_says_what_goes_in_and_what_does_not() {
    let (mut h, _) = save_dialog(what_is_open());
    for text in [
        "Guardar lo abierto como espacio de trabajo",
        "3 pestañas, en este orden:",
        "1. web-01",
        "3. Terminal local",
        "Activa: db-01",
        "Vista dividida: web-01, db-01 (2 columnas)",
        "Los túneles del gestor en marcha: Túnel a la base de datos",
        "El panel de estado abierto: Producción",
        "No se guardarán",
        "«nginx»: contenedor: no se puede reabrir",
    ] {
        assert!(h.sees(text), "falta {text:?} en {:?}", h.all_texts());
    }

    // Sin nombre no se guarda; con el de otro, tampoco.
    h.click("Guardar");
    assert!(h.sees("Ponle un nombre") && h.scene.saved.is_empty());
    h.click("nombre, p. ej. Guardia");
    h.type_text("guardia");
    h.key(egui::Key::Enter);
    assert!(h.sees("Ya hay un espacio de trabajo con ese nombre"));
    assert!(h.scene.saved.is_empty());

    // Con uno nuevo, sí (y sin el túnel, si se desmarca).
    h.click("guardia");
    h.key(egui::Key::End);
    for _ in 0.."guardia".len() {
        h.key(egui::Key::Backspace);
    }
    h.type_text("Noche");
    h.click("Los túneles del gestor en marcha");
    h.click("Guardar");
    match &h.scene.saved[..] {
        [request] => assert_eq!(
            (
                request.over,
                request.name.as_str(),
                request.tunnels,
                request.panels
            ),
            (None, "Noche", false, true)
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn saving_over_an_existing_one_and_with_nothing_open() {
    let (mut h, guardia) = save_dialog(what_is_open());
    h.click("Encima de uno que ya existe:");
    assert!(h.sees("Sustituir «Guardia»"));
    h.click("Sustituir «Guardia»");
    match &h.scene.saved[..] {
        [request] => assert_eq!((request.over, request.tunnels), (Some(guardia), true)),
        other => panic!("{other:?}"),
    }

    // Sin nada que se pueda reabrir: no se guarda, y se dice.
    let (mut h, _) = save_dialog(SaveContext {
        tabs: vec![],
        active: None,
        mosaic: None,
        unsaved: vec![("10.0.0.1".into(), "conexión rápida o enlace")],
        tunnels: vec![],
        panel: None,
    });
    assert!(h.sees("No hay nada abierto que se pueda guardar."));
    assert!(h.sees("Ninguna pestaña que se pueda reabrir."));
    assert!(h.sees("(no hay ninguno)"));
    h.type_text("Vacío");
    h.click("Guardar");
    assert!(h.scene.saved.is_empty());
    // Escape lo cierra sin guardar.
    h.key(egui::Key::Escape);
    assert!(h.scene.cancelled && h.scene.saved.is_empty());
}

// --- La pregunta al abrir ----------------------------------------------------

struct Question {
    question: OpenQuestion,
    answers: Vec<Answer>,
}

impl Scene for Question {
    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = &ui.ctx().clone();
        if let Some(answer) = self.question.show(ctx) {
            self.answers.push(answer);
        }
    }
}

fn question(open: usize) -> Harness<Question> {
    Harness::new(Question {
        question: OpenQuestion {
            id: Uuid::new_v4(),
            name: "Guardia".into(),
            open,
        },
        answers: vec![],
    })
}

#[test]
fn opening_with_tabs_open_asks_how() {
    let mut h = question(3);
    assert!(h.sees("Abrir «Guardia»"));
    assert!(h.sees("Ya hay 3 pestañas abiertas."));
    h.click("Cerrar lo abierto y abrir");
    assert_eq!(h.scene.answers, [Answer::Replace]);

    // Intro va a «Añadir a lo abierto», que no cierra nada; Escape cancela.
    let mut h = question(1);
    assert!(h.sees("Ya hay una pestaña abierta."));
    h.key(egui::Key::Enter);
    assert_eq!(h.scene.answers, [Answer::Add]);
    let mut h = question(1);
    h.key(egui::Key::Escape);
    assert_eq!(h.scene.answers, [Answer::Cancel]);
    let mut h = question(2);
    h.click("Añadir a lo abierto");
    assert_eq!(h.scene.answers, [Answer::Add]);
}

#[test]
fn a_workspace_reopens_a_followed_file_but_not_a_comparison() {
    // Un fichero seguido se guarda con su ruta y se vuelve a abrir solo.
    assert!(reopens_kind("seguir"));
    // Lo de siempre sigue entrando.
    for kind in ["terminal", "sftp", "ftp", "escritorio"] {
        assert!(reopens_kind(kind), "{kind}");
    }
    // Una comparación ni se guarda ni se reabre; un editor, tampoco.
    assert!(!reopens_kind("comparar"));
    assert!(!reopens_kind("editor"));
}

// --- El modo presentación ----------------------------------------------------

/// En la paleta un espacio se encuentra por su nombre de verdad, aunque salga
/// tapado.
#[test]
fn the_palette_finds_a_hidden_workspace_by_its_real_name() {
    use crate::ui::palette_view::{Palette, PaletteResult};
    struct Search(Palette, Vec<PaletteItem>, Option<PaletteAction>);
    impl Scene for Search {
        fn show(&mut self, ui: &mut egui::Ui) {
            if self.2.is_none()
                && let PaletteResult::Chosen(action) = self.0.show(ui.ctx(), &self.1)
            {
                self.2 = Some(action);
            }
        }
    }
    let workspaces = ["zzGuardia de Acme", "zzPruebas"].map(Workspace::new);
    mask::presenting(|| {
        let hidden = workspaces.each_ref().map(shown_name);
        let items = workspaces
            .iter()
            .map(|workspace| palette_item(workspace, "4 pestañas".into()))
            .collect();
        let mut h = Harness::new(Search(Palette::default(), items, None));
        assert!(!h.sees("zz") && h.sees(&hidden[0]) && h.sees(&hidden[1]));
        h.type_text("zzguardia");
        assert!(h.sees(&hidden[0]) && !h.sees(&hidden[1]));
        h.key(egui::Key::Enter);
        assert_eq!(
            h.scene.2,
            Some(PaletteAction::OpenWorkspace(workspaces[0].id))
        );
    });
}

/// Lo que se saltó al abrir el último sale tapado con el modo puesto y con sus
/// nombres sin él, se abriera como se abriera.
#[test]
fn what_was_skipped_is_only_hidden_while_presenting() {
    let mut workspace = Workspace::new("zzNoche");
    workspace.tabs = vec![
        serde_json::from_value(serde_json::json!({
            "sesion": Uuid::new_v4(), "tipo": "terminal", "etiqueta": "zzretirado",
        }))
        .unwrap(),
    ];
    let open = || {
        let tab = &workspace.tabs[0];
        let (why, name) = (why_skipped(tab, true), saved_name(tab));
        Report::new(&workspace, &[why.unwrap()], &[name.unwrap()])
    };
    for report in [mask::plain_mode(open), mask::presenting(open)] {
        let (mut h, _, _) = manager();
        h.scene.report = Some(report.text.clone());
        // (El espacio ya no está guardado, y el equipo tampoco.)
        let spaces = WorkspacesUi {
            report: Some(report),
            ..Default::default()
        };
        mask::presenting(|| {
            spaces.learn_names();
            h.settle();
            assert!(h.sees("Al abrir el último") && h.sees("el equipo ya no existe"));
            assert!(!h.sees("zz"), "{:?}", h.all_texts());
        });
        mask::plain_mode(|| {
            h.settle();
            assert!(h.sees("«zzNoche»") && h.sees("«zzretirado»"));
        });
    }
}
