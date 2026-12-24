//! Marcadores en la barra de ruta de cada panel: la estrella marca (o
//! desmarca) la carpeta que se está viendo y el menú 🔖 los lista para ir a
//! ellos, cambiarles el nombre o quitarlos. Los datos son de la aplicación
//! (véase [`super::Bookmarks`]): aquí solo se cambia la copia de la vista y
//! se avisa.

use egui::RichText;

use super::{Dialog, Place, SftpView};
use crate::i18n::tr;
use crate::mask;
use crate::sftp::bookmarks::{self, Bookmark};

/// Color de la estrella de una carpeta marcada.
const GOLD: egui::Color32 = egui::Color32::from_rgb(232, 182, 32);

/// Lo que se decide en el diálogo de un marcador.
pub(super) enum Outcome {
    Save(String),
    Remove,
    Cancel,
}

impl SftpView {
    fn bookmark_list(&self, place: Place) -> &[Bookmark] {
        match place {
            Place::Local => &self.bookmarks.local,
            Place::Left => &self.bookmarks.left,
            Place::Right => &self.bookmarks.remote,
        }
    }

    /// Para cambiar los marcadores de un panel; se anota que han cambiado.
    fn bookmark_list_mut(&mut self, place: Place) -> &mut Vec<Bookmark> {
        match place {
            Place::Local => {
                self.bookmarks.local_changed = true;
                &mut self.bookmarks.local
            }
            Place::Left => {
                self.bookmarks.left_changed = true;
                &mut self.bookmarks.left
            }
            Place::Right => {
                self.bookmarks.remote_changed = true;
                &mut self.bookmarks.remote
            }
        }
    }

    /// Por qué no se pueden cambiar los marcadores de un panel.
    fn bookmarks_locked(&self, place: Place) -> Option<String> {
        match place {
            Place::Local => None,
            Place::Left => self.bookmarks.left_locked.clone(),
            Place::Right => self.bookmarks.remote_locked.clone(),
        }
    }

    /// La carpeta que se ve en un panel, tal como se guarda al marcarla.
    fn shown_folder(&self, place: Place) -> String {
        match self.pane(place) {
            Some(pane) => pane.path.clone(),
            None => self.local_path.display().to_string(),
        }
    }

    /// Estrella y menú de marcadores, para pintarlos de derecha a izquierda
    /// detrás de la ruta (primero el menú, luego la estrella). Devuelve la
    /// carpeta a la que ir si se ha elegido un marcador.
    pub(super) fn bookmark_buttons(&mut self, ui: &mut egui::Ui, place: Place) -> Option<String> {
        let folder = self.shown_folder(place);
        let list = self.bookmark_list(place);
        let marked = bookmarks::position(list, &folder).map(|i| list[i].clone());
        let locked = self.bookmarks_locked(place);
        let remote = place != Place::Local;

        let mut jump = None;
        let mut rename = None;
        let mut remove = None;
        let list = self.bookmark_list(place).to_vec();
        let menu = ui.menu_button("🔖", |ui| {
            ui.set_min_width(240.0);
            if list.is_empty() {
                ui.label(
                    RichText::new(tr("Sin marcadores: ⭐ marca la carpeta que estás viendo"))
                        .weak(),
                );
            }
            for mark in &list {
                ui.horizontal(|ui| {
                    let path = mask::names(&mark.path);
                    if ui
                        .button(mask::names(mark.label()))
                        .on_hover_text(path)
                        .clicked()
                    {
                        jump = Some(mark.path.clone());
                        ui.close();
                    }
                    if locked.is_none() {
                        if ui
                            .small_button("✏")
                            .on_hover_text(tr("Cambiar el nombre"))
                            .clicked()
                        {
                            rename = Some(mark.clone());
                            ui.close();
                        }
                        if ui
                            .small_button("🗑")
                            .on_hover_text(tr("Quitar el marcador"))
                            .clicked()
                        {
                            remove = Some(mark.path.clone());
                        }
                    }
                });
            }
            if let Some(why) = &locked {
                ui.label(RichText::new(why).weak());
            }
        });
        menu.response.on_hover_text(if remote {
            tr("Marcadores de este servidor")
        } else {
            tr("Marcadores de las carpetas de este equipo")
        });
        let color = if marked.is_some() {
            GOLD
        } else {
            ui.visuals().weak_text_color()
        };
        let star = ui.add_enabled(
            locked.is_none() && !folder.is_empty(),
            egui::Button::new(RichText::new("⭐").color(color)),
        );
        let star = match (&locked, &marked) {
            (Some(why), _) => star.on_disabled_hover_text(why),
            (None, Some(_)) => star.on_hover_text(tr(
                "Carpeta marcada: cambiar el nombre del marcador o quitarlo",
            )),
            (None, None) => star.on_hover_text(tr("Marcar esta carpeta")),
        };
        if star.clicked() {
            self.dialog = Some(Dialog::Bookmark {
                place,
                name: marked.as_ref().map(|m| m.name.clone()).unwrap_or_default(),
                existing: marked.is_some(),
                path: folder,
                focused: false,
            });
        }

        if let Some(mark) = rename {
            self.dialog = Some(Dialog::Bookmark {
                place,
                path: mark.path,
                name: mark.name,
                existing: true,
                focused: false,
            });
        }
        if let Some(path) = remove {
            bookmarks::remove(self.bookmark_list_mut(place), &path);
        }
        jump
    }

    /// Aplica lo decidido en el diálogo de un marcador.
    pub(super) fn bookmark_outcome(&mut self, place: Place, path: &str, outcome: Outcome) {
        if self.bookmarks_locked(place).is_some() {
            return;
        }
        match outcome {
            Outcome::Cancel => {}
            Outcome::Save(name) => {
                if let Err(e) = bookmarks::save(self.bookmark_list_mut(place), path, &name) {
                    self.message = Some(super::Notice::new(e.to_string(), true));
                }
            }
            Outcome::Remove => {
                bookmarks::remove(self.bookmark_list_mut(place), path);
            }
        }
    }
}

/// Diálogo para marcar una carpeta o cambiar el nombre de su marcador.
pub(super) fn dialog_ui(
    ui: &mut egui::Ui,
    remote: bool,
    path: &str,
    name: &mut String,
    existing: bool,
    focused: &mut bool,
) -> Option<Outcome> {
    ui.heading(if existing {
        tr("Marcador")
    } else {
        tr("Marcar esta carpeta")
    });
    ui.label(if remote {
        tr("Carpeta del servidor:")
    } else {
        tr("Carpeta de este equipo:")
    });
    ui.add(egui::Label::new(RichText::new(mask::names(path)).monospace()).wrap());
    ui.label(tr("Nombre (opcional):"));
    let resp = ui.add(
        egui::TextEdit::singleline(name)
            .hint_text(tr("Sin nombre, se enseña la ruta"))
            .desired_width(f32::INFINITY),
    );
    if !*focused {
        resp.request_focus();
        *focused = true;
    }
    let enter = crate::ui::modal::pressed(ui, egui::Key::Enter);
    let mut outcome = None;
    ui.horizontal(|ui| {
        if ui.button(tr("Guardar")).clicked() || enter {
            outcome = Some(Outcome::Save(name.clone()));
        }
        if existing
            && ui
                .button(RichText::new(tr("Quitar el marcador")).color(ui.visuals().error_fg_color))
                .clicked()
        {
            outcome = Some(Outcome::Remove);
        }
        if ui.button(tr("Cancelar")).clicked() {
            outcome = Some(Outcome::Cancel);
        }
    });
    outcome
}
