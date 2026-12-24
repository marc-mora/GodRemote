//! Los fallos de una operación con su motivo. Hasta ahora el explorador
//! decía cuántos ficheros habían fallado («No se ha copiado nada, 4 con
//! errores») y tiraba el motivo: aquí se guardan y se pueden ver.
//!
//! El aviso de la operación es pulsable y abre esta ventana, con cada
//! fichero y su error y un botón para copiarlo todo como texto. Con un solo
//! fallo el motivo sale ya en el propio aviso, sin abrir nada.

use egui::RichText;

use crate::i18n::tr;
use crate::mask;
use crate::trf;

/// Lo que no se ha podido hacer en una operación.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Issues {
    /// Qué no se ha podido hacer, en plural: «No se han podido copiar».
    pub(crate) title: String,
    /// Fichero y motivo (ya saneados: véase [`crate::sftp::shown_error`]).
    pub(crate) items: Vec<(String, String)>,
    /// Fallos que no se detallan, porque hay un tope.
    pub(crate) more: u32,
}

impl Issues {
    pub(crate) fn new(title: String, items: Vec<(String, String)>, failed: u32) -> Self {
        let more = failed.saturating_sub(items.len() as u32);
        Self { title, items, more }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty() && self.more == 0
    }

    /// El motivo, cuando hay uno solo: así sale en el aviso sin tener que
    /// abrir nada.
    pub(crate) fn only_reason(&self) -> Option<&str> {
        match (&self.items[..], self.more) {
            ([(_, reason)], 0) => Some(reason.as_str()),
            _ => None,
        }
    }

    /// Todo como texto, para el portapapeles.
    pub(crate) fn as_text(&self) -> String {
        let mut out = self.title.clone();
        for (path, error) in &self.items {
            out.push_str(&format!("\n{path}\n    {error}"));
        }
        if self.more > 0 {
            out.push_str(&format!("\n{}", trf!("…y {n} más", n = self.more)));
        }
        out
    }

    /// La lista, para el texto emergente del aviso y para la ventana.
    pub(crate) fn list_ui(&self, ui: &mut egui::Ui, shown: usize) {
        ui.strong(mask::names(&self.title));
        for (path, error) in self.items.iter().take(shown) {
            // (Copiados salen los de verdad; véase `crate::mask`.)
            ui.label(RichText::new(mask::names(path)).monospace());
            ui.label(RichText::new(mask::message(error)).weak());
        }
        let hidden = self.items.len().saturating_sub(shown) as u32;
        let more = self.more + hidden;
        if more > 0 {
            ui.label(trf!("…y {n} más", n = more));
        }
    }
}

/// La ventana con los fallos. Devuelve `false` cuando hay que cerrarla.
pub(crate) fn window(ctx: &egui::Context, issues: &Issues) -> bool {
    let mut open = true;
    let size = egui::vec2(520.0, 320.0);
    egui::Window::new(tr("Qué ha fallado"))
        .id(egui::Id::unique("sftp_issues"))
        .open(&mut open)
        .collapsible(false)
        .default_size(size)
        // En medio: así no tapa la barra de herramientas del explorador.
        .default_pos(ctx.content_rect().center() - size / 2.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(trf!(
                        "{n} sin terminar",
                        n = issues.items.len() as u32 + issues.more
                    ))
                    .weak(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(tr("Copiar"))
                        .on_hover_text(tr("Copiar la lista al portapapeles"))
                        .clicked()
                    {
                        ui.ctx().copy_text(issues.as_text());
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("sftp_issues_list")
                .auto_shrink([false, false])
                .show(ui, |ui| issues.list_ui(ui, usize::MAX));
        });
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issues(items: &[(&str, &str)], failed: u32) -> Issues {
        Issues::new(
            "No se han podido copiar:".into(),
            items
                .iter()
                .map(|(p, e)| (p.to_string(), e.to_string()))
                .collect(),
            failed,
        )
    }

    #[test]
    fn a_single_failure_gives_its_reason_and_several_are_counted() {
        let one = issues(&[("/srv/a.txt", "Permiso denegado")], 1);
        assert_eq!(one.only_reason(), Some("Permiso denegado"));
        let two = issues(
            &[("/srv/a.txt", "Permiso denegado"), ("/srv/b", "No existe")],
            2,
        );
        assert_eq!(two.only_reason(), None);
        // Con fallos de más que no se detallan tampoco hay «el motivo».
        let capped = issues(&[("/srv/a.txt", "Permiso denegado")], 40);
        assert_eq!(capped.only_reason(), None);
        assert_eq!(capped.more, 39);
        assert!(issues(&[], 0).is_empty());
    }

    #[test]
    fn the_text_for_the_clipboard_has_every_file_and_its_reason() {
        let issues = issues(
            &[("/srv/a.txt", "Permiso denegado"), ("/srv/b", "No existe")],
            5,
        );
        assert_eq!(
            issues.as_text(),
            "No se han podido copiar:\n/srv/a.txt\n    Permiso denegado\n/srv/b\n    No existe\n\
             …y 3 más"
        );
    }
}
