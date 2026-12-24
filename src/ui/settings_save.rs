//! Cuándo se guardan los ajustes que se cambian en sus ventanas.
//!
//! Un control deslizante cambia su ajuste en cada fotograma mientras se
//! arrastra, y escribir `settings.json` sesenta veces por segundo no le sirve a
//! nadie (la sincronización, además, lo vería cambiar sin parar). Quien cambia
//! algo así lo apunta con [`App::settings_changed`], y [`App::settings_tick`] lo
//! guarda en cuanto se suelta el ratón o, si no se suelta, una vez por segundo.
//! Lo que quede al cerrar la aplicación, o cuando la sincronización va a leer el
//! fichero, se guarda en ese momento ([`App::flush_settings`]).

use std::time::{Duration, Instant};

use super::App;
use crate::trf;

/// Cada cuánto se guarda, como mucho, mientras se arrastra.
const EVERY: Duration = Duration::from_secs(1);

/// Desde cuándo hay ajustes cambiados sin guardar.
#[derive(Default)]
pub(super) struct Unsaved(Option<Instant>);

impl Unsaved {
    fn note(&mut self, now: Instant) {
        self.0.get_or_insert(now);
    }

    /// Lo que falta para guardarlos (nada, si no se está arrastrando), o `None`
    /// si no hay nada que guardar.
    fn wait(&self, dragging: bool, now: Instant) -> Option<Duration> {
        let waited = now.saturating_duration_since(self.0?);
        Some(if dragging {
            EVERY.saturating_sub(waited)
        } else {
            Duration::ZERO
        })
    }
}

impl App {
    /// Los ajustes han cambiado: se guardarán enseguida.
    pub(super) fn settings_changed(&mut self) {
        self.settings_unsaved.note(Instant::now());
    }

    /// Guarda los ajustes que hayan cambiado, si ya toca. Al final de cada
    /// fotograma, cuando ya han pasado todas las ventanas.
    pub(super) fn settings_tick(&mut self, ctx: &egui::Context) {
        let dragging = ctx.input(|i| i.pointer.any_down());
        match self.settings_unsaved.wait(dragging, Instant::now()) {
            None => {}
            Some(rest) if rest.is_zero() => self.flush_settings(),
            // (El ratón puede quedarse quieto sin soltarse.)
            Some(rest) => ctx.request_repaint_after(rest),
        }
    }

    /// Guarda ya los ajustes que hayan cambiado.
    pub(super) fn flush_settings(&mut self) {
        if self.settings_unsaved.0.take().is_none() {
            return;
        }
        if let Err(e) = self.settings.save(&crate::paths::settings_file()) {
            self.notify(
                trf!(
                    "No se pudieron guardar las preferencias: {error}",
                    error = format!("{e:#}")
                ),
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_is_saved_once_a_second_and_when_it_ends() {
        let start = Instant::now();
        let at = |frame: u32| start + Duration::from_secs(1) * frame / 60;
        let mut unsaved = Unsaved::default();
        assert_eq!(unsaved.wait(false, start), None, "no ha cambiado nada");
        // Tres segundos y medio arrastrando, con un cambio en cada fotograma.
        let mut saves = 0;
        for frame in 0..210 {
            unsaved.note(at(frame));
            if unsaved.wait(true, at(frame)).unwrap().is_zero() {
                unsaved = Unsaved::default();
                saves += 1;
            }
        }
        assert_eq!(saves, 3);
        // Lo último sigue pendiente: se guarda al soltar o, con el ratón quieto,
        // cuando le toca.
        let rest = unsaved.wait(true, at(210)).unwrap();
        assert!(!rest.is_zero() && rest < EVERY);
        assert_eq!(unsaved.wait(true, at(210) + rest), Some(Duration::ZERO));
        assert_eq!(unsaved.wait(false, at(210)), Some(Duration::ZERO));
    }
}
