//! La parte izquierda de la barra de estado: el túnel que se tiene a mano y
//! los avisos, que le piden el sitio prestado un rato.
//!
//! A la izquierda sale un túnel del gestor —el favorito o, si no hay, el que
//! esté en marcha— con su nombre y su estado, de los mismos colores que el
//! gestor. Al pulsarlo se inicia o se para; con el botón derecho se abre el
//! gestor o se cambia el favorito. Cuando llega un aviso, ocupa ese sitio
//! unos segundos y después vuelve el túnel; los que lleguen mientras esperan
//! su turno, así que no se pierde ninguno ni se queda pegado.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use egui::{Color32, RichText};
use uuid::Uuid;

use super::{App, TunnelRun};
use crate::i18n::tr;
use crate::theme::{error_color, ok_color, warn_color};
use crate::trf;
use crate::tunnel_manager::{RunState, TunnelStore};

/// Lo que dura un aviso en la barra; los errores, más (son los que importa
/// leer).
const TTL: Duration = Duration::from_secs(6);
const ERROR_TTL: Duration = Duration::from_secs(15);
/// Con otros esperando turno, cada uno se enseña solo esto: así una ráfaga
/// de avisos no deja la barra ocupada un minuto.
const BUSY_TTL: Duration = Duration::from_secs(3);
/// Avisos que esperan turno, como mucho (si llegan más, se van los más
/// antiguos).
const MAX_QUEUED: usize = 32;

/// Un aviso de la barra de estado.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Notice {
    pub text: String,
    pub is_error: bool,
}

impl Notice {
    fn ttl(&self) -> Duration {
        if self.is_error { ERROR_TTL } else { TTL }
    }
}

/// Los avisos de la barra, por turnos: el de ahora y los que esperan.
#[derive(Default)]
pub(super) struct Notices {
    /// El que se está enseñando y desde cuándo.
    current: Option<(Notice, Instant)>,
    queue: VecDeque<Notice>,
    /// Cuántos avisos se han dado (para saber si algo ha avisado mientras se
    /// hacía una tarea larga).
    given: u64,
}

impl Notices {
    /// Anota un aviso. Si es el mismo que se está enseñando, le da cuerda
    /// otra vez en vez de repetirlo.
    pub(super) fn push(&mut self, text: String, is_error: bool) {
        self.push_at(text, is_error, Instant::now());
    }

    fn push_at(&mut self, text: String, is_error: bool, now: Instant) {
        let notice = Notice { text, is_error };
        self.given += 1;
        if let Some((current, since)) = &mut self.current
            && *current == notice
        {
            *since = now;
            return;
        }
        if self.queue.back() == Some(&notice) {
            return;
        }
        self.queue.push_back(notice);
        while self.queue.len() > MAX_QUEUED {
            self.queue.pop_front();
        }
        // Si no hay nada a la vista, le toca ya.
        self.tick(now);
    }

    /// Da paso al siguiente aviso si el de ahora ya ha cumplido su tiempo.
    /// Devuelve dentro de cuánto hay que volver a pintar, mientras haya algo
    /// que enseñar.
    pub(super) fn tick(&mut self, now: Instant) -> Option<Duration> {
        loop {
            if self.current.is_none() {
                self.current = self.queue.pop_front().map(|notice| (notice, now));
            }
            let (notice, since) = self.current.as_ref()?;
            // Con otros esperando, el de ahora se despacha antes.
            let ttl = if self.queue.is_empty() {
                notice.ttl()
            } else {
                notice.ttl().min(BUSY_TTL)
            };
            let shown = now.saturating_duration_since(*since);
            if shown < ttl {
                return Some(ttl - shown);
            }
            self.current = None;
            if self.queue.is_empty() {
                return None;
            }
        }
    }

    /// Algo tapa la barra: mientras nadie puede leerlo, el aviso de turno no
    /// gasta su tiempo.
    pub(super) fn hold(&mut self, now: Instant) {
        if let Some((_, since)) = &mut self.current {
            *since = now;
        }
    }

    /// El aviso que está ocupando el sitio del túnel, si hay alguno.
    pub(super) fn current(&self) -> Option<&Notice> {
        self.current.as_ref().map(|(notice, _)| notice)
    }

    /// El último aviso que se ha dado, si no se ha ido ya.
    pub(super) fn last(&self) -> Option<&Notice> {
        self.queue.back().or(self.current())
    }

    /// Cuántos avisos se han dado en total; si el número no ha cambiado,
    /// nada ha avisado mientras.
    pub(super) fn given(&self) -> u64 {
        self.given
    }
}

/// Qué túnel enseña la barra de estado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pick {
    /// Uno concreto: el favorito o el único que está en marcha.
    One { id: Uuid, favorite: bool },
    /// Varios en marcha y ninguno favorito: solo la cuenta.
    Many(usize),
    /// Hay túneles guardados, pero ninguno favorito ni en marcha.
    Idle,
    /// No hay túneles.
    Nothing,
}

/// El túnel que sale en la barra: el favorito, si lo hay; si no, el que esté
/// en marcha (y si hay varios, cuántos). `running` son los que están
/// conectando o activos.
pub(super) fn pick(store: &TunnelStore, running: &[Uuid]) -> Pick {
    if let Some(favorite) = store.favorite() {
        return Pick::One {
            id: favorite.id,
            favorite: true,
        };
    }
    // (En el orden del gestor, para que no baile de una vuelta a otra.)
    let mut live = store
        .tunnels
        .iter()
        .filter(|tunnel| running.contains(&tunnel.id));
    match (live.next(), live.count()) {
        (None, _) if store.tunnels.is_empty() => Pick::Nothing,
        (None, _) => Pick::Idle,
        (Some(tunnel), 0) => Pick::One {
            id: tunnel.id,
            favorite: false,
        },
        (Some(_), rest) => Pick::Many(rest + 1),
    }
}

/// Nombre del estado de un túnel y su color (los del gestor); sin color, se
/// escribe atenuado.
fn state_label(run: Option<&TunnelRun>) -> (String, Option<Color32>) {
    let Some(run) = run else {
        return (tr("Detenido").into(), None);
    };
    if run.retrying() {
        return (tr("Reconectando…").into(), Some(warn_color()));
    }
    match &run.running.state {
        RunState::Active => (tr("En marcha").into(), Some(ok_color())),
        RunState::Connecting(_) => (tr("Iniciando…").into(), Some(warn_color())),
        RunState::Failed(_) => (tr("Fallido").into(), Some(error_color())),
        RunState::Stopped => (tr("Detenido").into(), None),
    }
}

/// Recorta `name` para que, con `head` delante y `tail` detrás, quepa en
/// `room`: el nombre del túnel se acorta antes de empujar nada.
fn fit_name(ui: &egui::Ui, head: &str, name: &str, tail: &str, room: f32) -> String {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = |text: String| {
        ui.painter()
            .layout_no_wrap(text, font.clone(), Color32::WHITE)
            .size()
            .x
    };
    if width(format!("{head}{name}{tail}")) <= room {
        return name.to_string();
    }
    let chars: Vec<char> = name.chars().collect();
    // Cuántos caracteres caben, buscando por mitades.
    let (mut fits, mut too_many) = (0, chars.len());
    while fits < too_many {
        let half = (fits + too_many).div_ceil(2);
        let candidate: String = chars[..half].iter().collect();
        if width(format!("{head}{candidate}…{tail}")) <= room {
            fits = half;
        } else {
            too_many = half - 1;
        }
    }
    let kept: String = chars[..fits].iter().collect();
    format!("{kept}…")
}

/// Lo que se pide desde el menú del túnel de la barra.
enum ChipAction {
    /// Iniciarlo o pararlo, según esté.
    Toggle,
    /// Ponerle o quitarle la marca de favorito.
    Favorite(bool),
    Manager,
}

/// Un texto de la barra que se puede pulsar.
fn clickable(ui: &mut egui::Ui, text: RichText, hover: impl Into<String>) -> egui::Response {
    ui.add(
        egui::Label::new(text)
            .truncate()
            .sense(egui::Sense::click()),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(hover.into())
}

impl App {
    /// La parte izquierda de la barra de estado: el aviso de turno o, si no
    /// hay ninguno, el túnel.
    pub(super) fn status_left(&mut self, ui: &mut egui::Ui) {
        if let Some(after) = self.notices.tick(Instant::now()) {
            ui.ctx().request_repaint_after(after);
        }
        if let Some(notice) = self.notices.current() {
            let color = if notice.is_error {
                ui.visuals().error_fg_color
            } else {
                ok_color()
            };
            // Los avisos llevan nombres de equipos, usuarios y direcciones, y
            // lo que contestan los servidores: con el modo presentación se
            // tapan todos (`crate::mask`).
            let text = crate::mask::foreign(&notice.text).into_owned();
            ui.add(egui::Label::new(RichText::new(&text).color(color)).truncate())
                .on_hover_text(&text);
            return;
        }
        self.tunnel_status(ui);
    }

    /// El aviso de que el modo presentación está puesto: a la derecha de la
    /// barra, bien visible, para que nadie trabaje una hora creyendo que
    /// los nombres que ve son los de verdad. Al pulsarlo se quita (véase
    /// [`crate::mask`]).
    pub(super) fn presentation_status(&mut self, ui: &mut egui::Ui) {
        if !self.settings.presentation {
            return;
        }
        let text = RichText::new(tr("🕶 Modo presentación")).color(warn_color());
        let hover = tr(
            "Los nombres de los equipos, los usuarios y las direcciones salen tapados en toda la \
             aplicación. No cambia lo que se conecta, ni lo que se copia, ni lo que se guarda en \
             un fichero.\n\nPulsa para quitarlo",
        );
        if clickable(ui, text, hover).clicked() {
            self.toggle_presentation();
        }
        ui.separator();
    }

    /// El túnel de la barra de estado.
    fn tunnel_status(&mut self, ui: &mut egui::Ui) {
        let running: Vec<Uuid> = self
            .tunnel_runs
            .iter()
            .filter(|(_, run)| run.running.is_running() || run.retrying())
            .map(|(id, _)| *id)
            .collect();
        match pick(&self.tunnel_store, &running) {
            // Sin túneles guardados, la barra se queda para los avisos.
            Pick::Nothing => {}
            Pick::Idle => {
                // Discreto: solo la puerta al gestor.
                let hover = tr(
                    "Ningún túnel en marcha. Pulsa para abrir el gestor de túneles; allí puedes \
                     marcar uno como favorito para tenerlo siempre aquí",
                );
                if clickable(ui, RichText::new(tr("🔀 Túneles")).weak(), hover).clicked() {
                    self.open_tunnels_window();
                }
            }
            Pick::Many(count) => {
                let text =
                    RichText::new(trf!("🔀 {n} túneles en marcha", n = count)).color(ok_color());
                let hover = tr(
                    "Pulsa para abrir el gestor de túneles; marca uno como favorito para \
                     tenerlo siempre aquí",
                );
                if clickable(ui, text, hover).clicked() {
                    self.open_tunnels_window();
                }
            }
            Pick::One { id, favorite } => self.tunnel_chip(ui, id, favorite),
        }
    }

    /// El túnel de la barra, con su nombre y su estado: al pulsarlo se
    /// inicia o se para.
    fn tunnel_chip(&mut self, ui: &mut egui::Ui, id: Uuid, favorite: bool) {
        let Some(tunnel) = self.tunnel_store.get(id) else {
            return;
        };
        let run = self.tunnel_runs.get(&id);
        let running = run.is_some_and(|run| run.running.is_running() || run.retrying());
        let (state, color) = state_label(run);
        let name = crate::mask::names(&tunnel.display_name()).into_owned();
        let describe = crate::mask::names(&tunnel.tunnel.describe()).into_owned();
        // El nombre se recorta antes que empujar lo que hay a la derecha.
        let (head, tail) = ("🔀 ", format!(" · {state}"));
        let short = fit_name(ui, head, &name, &tail, ui.available_width());
        let text = RichText::new(format!("{head}{short}{tail}"));
        let text = match color {
            Some(color) => text.color(color),
            None => text.weak(),
        };
        let what = if favorite {
            tr("Favorito de la barra")
        } else {
            tr("En marcha ahora mismo")
        };
        let action = if running {
            tr("Pulsa para detenerlo")
        } else {
            tr("Pulsa para iniciarlo")
        };
        let response = clickable(
            ui,
            text,
            format!(
                "{name} · {describe}\n{state} · {what}\n\n{action}\n{}",
                tr("Botón derecho: más opciones")
            ),
        );
        let mut action = response.clicked().then_some(ChipAction::Toggle);
        response.context_menu(|ui| {
            let label = if running {
                tr("⏹ Detener")
            } else {
                tr("▶ Iniciar")
            };
            if ui.button(label).clicked() {
                action = Some(ChipAction::Toggle);
                ui.close();
            }
            ui.separator();
            if favorite {
                if ui.button(tr("Quitar de la barra")).clicked() {
                    action = Some(ChipAction::Favorite(false));
                    ui.close();
                }
            } else if ui.button(tr("⭐ Fijar en la barra")).clicked() {
                action = Some(ChipAction::Favorite(true));
                ui.close();
            }
            if ui.button(tr("🔀 Gestor de túneles…")).clicked() {
                action = Some(ChipAction::Manager);
                ui.close();
            }
        });
        match action {
            Some(ChipAction::Toggle) if running => self.stop_tunnel(id),
            Some(ChipAction::Toggle) => {
                if let Err(e) = self.start_tunnel(id) {
                    self.notify(e, true);
                }
            }
            Some(ChipAction::Favorite(wanted)) => self.set_tunnel_favorite(id, wanted),
            Some(ChipAction::Manager) => self.open_tunnels_window(),
            None => {}
        }
    }

    /// Abre el gestor de túneles (si ya está abierto, no pierde lo que se
    /// esté escribiendo en él).
    fn open_tunnels_window(&mut self) {
        if self.tunnels_window.is_none() {
            self.tunnels_window = Some(super::TunnelsWindow::new(&self.tunnel_store));
        }
    }

    /// Marca (o desmarca) el túnel que sale siempre en la barra.
    fn set_tunnel_favorite(&mut self, id: Uuid, favorite: bool) {
        if !self.tunnel_store.set_favorite(id, favorite) {
            return;
        }
        if let Err(e) = self.tunnel_store.save(&crate::paths::tunnels_file()) {
            self.notify(
                trf!("No se pudo guardar: {error}", error = format!("{e:#}")),
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tunnel_manager::SavedTunnel;

    fn store(count: usize) -> TunnelStore {
        TunnelStore {
            tunnels: (0..count)
                .map(|n| SavedTunnel {
                    name: format!("Túnel {n}"),
                    ..Default::default()
                })
                .collect(),
        }
    }

    #[test]
    fn a_long_name_is_cut_before_it_pushes_anything() {
        let ctx = egui::Context::default();
        let name = "Proxmox del centro de datos de Madrid";
        let (head, tail) = ("🔀 ", " · En marcha");
        // Lo que ocupa cada candidato, para comprobar que de verdad cabe.
        let measure = |ui: &egui::Ui, text: &str| {
            let font = egui::TextStyle::Body.resolve(ui.style());
            ui.painter()
                .layout_no_wrap(text.to_string(), font, Color32::WHITE)
                .size()
                .x
        };
        let fit = |room: f32| {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let short = fit_name(ui, head, name, tail, room);
                let width = measure(ui, &format!("{head}{short}{tail}"));
                ui.data_mut(|d| d.insert_temp(egui::Id::NULL, (short, width)));
            });
            output.textures_delta.clear();
            ctx.data(|d| d.get_temp::<(String, f32)>(egui::Id::NULL).unwrap())
        };
        // (La primera vuelta carga las fuentes; sin ellas no se puede medir.)
        fit(1000.0);
        // Con sitio de sobra, el nombre entero.
        let (whole, needed) = fit(1000.0);
        assert_eq!(whole, name);
        assert!(needed > 0.0 && needed <= 1000.0);
        // Con menos sitio se recorta: cabe en lo que hay y, cuanto menos
        // sitio, menos nombre.
        let mut last = name.chars().count();
        for room in [needed - 1.0, needed * 0.6, needed * 0.3, 10.0] {
            let (short, width) = fit(room);
            let kept = short.chars().count();
            assert!(short.ends_with('…') && kept < last, "{room}: {short:?}");
            last = kept;
            // (Salvo cuando ni «…» cabe: ahí se enseña lo mínimo.)
            assert!(width <= room || kept == 1, "{room}: {short:?} {width}");
            if kept == 1 {
                break;
            }
        }
        // Y con casi nada, solo la señal de que hay más.
        assert_eq!(fit(10.0).0, "…");
    }

    #[test]
    fn the_bar_shows_the_favorite_or_what_is_running() {
        // Sin túneles, nada.
        assert_eq!(pick(&TunnelStore::default(), &[]), Pick::Nothing);
        // Con túneles pero ninguno favorito ni en marcha, solo la puerta al
        // gestor.
        let mut store = store(3);
        assert_eq!(pick(&store, &[]), Pick::Idle);
        // El que esté en marcha.
        let ids: Vec<Uuid> = store.tunnels.iter().map(|t| t.id).collect();
        assert_eq!(
            pick(&store, &[ids[1]]),
            Pick::One {
                id: ids[1],
                favorite: false
            }
        );
        // Varios en marcha: la cuenta.
        assert_eq!(pick(&store, &[ids[2], ids[0]]), Pick::Many(2));
        assert_eq!(pick(&store, &ids), Pick::Many(3));
        // El favorito manda, esté en marcha o no.
        store.set_favorite(ids[2], true);
        let favorite = Pick::One {
            id: ids[2],
            favorite: true,
        };
        assert_eq!(pick(&store, &[]), favorite);
        assert_eq!(pick(&store, &[ids[0], ids[1]]), favorite);
        // Lo que ya no existe no cuenta.
        store.set_favorite(ids[2], false);
        store.remove(ids[2]);
        assert_eq!(pick(&store, &[ids[2]]), Pick::Idle);
    }

    #[test]
    fn notices_take_turns_and_give_the_place_back() {
        let mut notices = Notices::default();
        let at = Instant::now();
        assert!(notices.current().is_none());
        assert_eq!(notices.tick(at), None);

        // El primer aviso se enseña ya.
        notices.push_at("Uno".into(), false, at);
        assert_eq!(
            notices.current().map(|n| n.text.clone()),
            Some("Uno".into())
        );
        // Y se va al cumplir su tiempo, dejando el sitio al túnel.
        assert!(notices.tick(at + TTL - Duration::from_millis(1)).is_some());
        assert_eq!(notices.tick(at + TTL), None);
        assert!(notices.current().is_none());

        // Lo que llega mientras hay uno a la vista espera su turno.
        notices.push_at("Uno".into(), false, at);
        notices.push_at("Dos".into(), true, at);
        notices.push_at("Tres".into(), false, at);
        assert_eq!(
            notices.current().map(|n| n.text.clone()),
            Some("Uno".into())
        );
        // Con cola, cada uno se despacha antes (incluso un error).
        notices.tick(at + BUSY_TTL);
        assert_eq!(
            notices.current().map(|n| n.text.clone()),
            Some("Dos".into())
        );
        notices.tick(at + BUSY_TTL * 2);
        assert_eq!(
            notices.current().map(|n| n.text.clone()),
            Some("Tres".into())
        );
        // El último, ya sin cola, se queda su tiempo entero.
        let at = at + BUSY_TTL * 2;
        assert!(notices.tick(at + TTL - Duration::from_millis(1)).is_some());
        assert_eq!(notices.tick(at + TTL), None);
        assert!(notices.current().is_none());

        // Un error solo se queda más tiempo.
        notices.push_at("Fallo".into(), true, at);
        assert!(notices.tick(at + TTL).is_some());
        assert_eq!(notices.tick(at + ERROR_TTL), None);

        // El mismo aviso repetido no se encola dos veces: le da cuerda.
        notices.push_at("Uno".into(), false, at);
        notices.push_at("Uno".into(), false, at + TTL / 2);
        assert!(notices.queue.is_empty());
        assert!(notices.tick(at + TTL).is_some());
        assert_eq!(
            notices.current().map(|n| n.text.clone()),
            Some("Uno".into())
        );

        // Ni se acumulan sin fin.
        let mut notices = Notices::default();
        for n in 0..MAX_QUEUED + 10 {
            notices.push_at(format!("Aviso {n}"), false, at);
        }
        assert!(notices.queue.len() <= MAX_QUEUED);
        // El último que llegó no se pierde.
        assert_eq!(
            notices.queue.back().map(|n| n.text.clone()),
            Some(format!("Aviso {}", MAX_QUEUED + 9))
        );
    }

    #[test]
    fn a_covered_notice_does_not_run_out() {
        let mut notices = Notices::default();
        let at = Instant::now();
        notices.push_at("Uno".into(), false, at);
        notices.push_at("Dos".into(), false, at);
        // Tapada un rato largo: al destaparla empieza a contar el primero, y
        // el que espera sigue esperando.
        let uncovered = at + ERROR_TTL;
        notices.hold(uncovered);
        assert_eq!(notices.tick(uncovered), Some(BUSY_TTL));
        assert_eq!(notices.current().map(|n| n.text.as_str()), Some("Uno"));
        notices.tick(uncovered + BUSY_TTL);
        assert_eq!(notices.current().map(|n| n.text.as_str()), Some("Dos"));
        // Sin avisos no hay nada que guardar.
        assert_eq!(notices.tick(uncovered + BUSY_TTL + TTL), None);
        notices.hold(uncovered);
        assert!(notices.current().is_none());
    }
}
