//! (Véase `updater_view.rs`.) La edición sin aviso de versiones no pregunta
//! ni descarga nada: aquí no hay nada que ver.

use super::{App, SavedTabs};
use crate::activity::Item;
use crate::theme::Settings;
use crate::update_check::Waker;

pub(super) struct UpdateUi;

impl UpdateUi {
    pub(super) fn start(
        _rt: &tokio::runtime::Handle,
        _settings: &Settings,
        _waker: Waker,
    ) -> (Self, Option<SavedTabs>) {
        (Self, None)
    }

    pub(super) fn came_back(&self) -> bool {
        false
    }
}

impl App {
    pub(super) fn update_sync(&mut self) {
        // (Aquí nunca hay ninguna.)
        let _ = self.updates.notice(self.settings.check_updates);
    }

    pub(super) fn update_notice(&mut self, _ui: &mut egui::Ui) {}

    pub(super) fn show_update(&mut self) {}

    pub(super) fn update_window_ui(&mut self, _ctx: &egui::Context) {}

    pub(super) fn update_leave(&mut self) {}

    pub(super) fn update_items(&self, _items: &mut Vec<Item>) {}

    pub(super) fn stop_update(&mut self) {}
}

pub(super) fn settings_part(_ui: &mut egui::Ui, _settings: &mut Settings) {}

pub(super) fn news_ui(_ui: &mut egui::Ui) {}
