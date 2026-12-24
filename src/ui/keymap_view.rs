//! ⚙ Ajustes → Teclado: el interruptor de los atajos de la aplicación, el
//! editor del mapa de teclas ([`crate::keymap`]) y lo que hace el ratón en
//! el terminal.

use egui::{Event, Key, RichText};

use crate::i18n::tr;
use crate::keymap::{self, Action, KeyboardSettings, MAX_PER_ACTION};
use crate::macros::{MacroStore, Shortcut, is_modifier_key};
use crate::theme::Settings;
use crate::trf;

/// Qué hace la combinación que se espera.
#[derive(Clone, Copy, PartialEq)]
enum Capture {
    /// Sustituye a las que tenga la acción.
    Replace(Action),
    /// Se añade a las que tenga.
    Add(Action),
}

impl Capture {
    fn action(self) -> Action {
        match self {
            Capture::Replace(action) | Capture::Add(action) => action,
        }
    }
}

#[derive(Default)]
pub struct KeymapEditor {
    /// Esperando la combinación de una acción.
    capture: Option<Capture>,
    /// Último aviso: texto y color (error, aviso o hecho).
    message: Option<(String, Tone)>,
    /// Atajos de los snippets, con su nombre (para no pisarlos). Se leen al
    /// abrir el editor y al empezar a esperar una combinación.
    snippets: Option<Vec<(Shortcut, String)>>,
}

#[derive(Clone, Copy)]
enum Tone {
    Error,
    Warning,
    Done,
}

/// Los atajos de los snippets guardados.
fn snippet_shortcuts() -> Vec<(Shortcut, String)> {
    MacroStore::load(&crate::paths::macros_file())
        .unwrap_or_default()
        .macros
        .into_iter()
        .filter_map(|m| m.shortcut.map(|s| (s, m.name)))
        .collect()
}

/// La combinación que se acaba de pulsar, si hay alguna. Se queda con los
/// eventos de teclado del fotograma para que no lleguen a nadie más.
enum Pressed {
    Combo(Shortcut),
    Cancel,
}

fn take_pressed(ctx: &egui::Context) -> Option<Pressed> {
    ctx.input_mut(|i| {
        let modifiers = i.modifiers;
        let mut pressed = None;
        // Con el Ctrl derecho, la combinación es solo suya.
        let mut right = keymap::right_ctrl_at_frame_start();
        i.events.retain(|event| {
            right = keymap::right_ctrl_after(event, right);
            match event {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    // Ctrl, Alt o Mayús sueltos: se sigue esperando la tecla.
                    if *key == Key::Escape && modifiers.is_none() {
                        pressed.get_or_insert(Pressed::Cancel);
                    } else if !is_modifier_key(*key) {
                        let combo = Shortcut::pressed(*key, *modifiers, right);
                        pressed.get_or_insert(Pressed::Combo(combo));
                    }
                    false
                }
                // Ctrl+C, Ctrl+V… llegan ya convertidos por el sistema.
                Event::Copy | Event::Cut | Event::Paste(_) => {
                    let combos = keymap::clipboard_combos(event, modifiers, right);
                    if let Some(combo) = combos.first() {
                        pressed.get_or_insert(Pressed::Combo(*combo));
                    }
                    false
                }
                Event::Text(_) | Event::Key { .. } => false,
                _ => true,
            }
        });
        pressed
    })
}

impl KeymapEditor {
    /// Está esperando una combinación: los atajos no deben actuar.
    pub fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        if let Some(capture) = self.capture {
            self.capture_ui(ui.ctx(), capture, &mut settings.keyboard);
        }
        ui.strong(tr("Teclado"));
        ui.checkbox(
            &mut settings.app_shortcuts,
            tr("Atajos de la aplicación (paleta de órdenes y pestañas)"),
        )
        .on_hover_text(tr(
            "Desactivados, esas combinaciones llegan al terminal o al escritorio remoto. Los \
             atajos del terminal (buscar, indicadores, copiar y pegar, otra consola) no dependen \
             de esto",
        ));
        egui::CollapsingHeader::new(tr("Atajos de teclado"))
            .id_salt("keymap_editor")
            .show(ui, |ui| self.editor(ui, settings));
        let keyboard = &mut settings.keyboard;
        ui.checkbox(
            &mut keyboard.right_click_paste,
            tr("El botón derecho pega en el terminal"),
        )
        .on_hover_text(tr(
            "Como en PuTTY. Lo pegado pasa por la misma protección de pegado de varias líneas; \
             el menú del terminal se abre entonces con Ctrl+clic derecho. Si el programa del \
             servidor usa el ratón (htop, mc…), el botón derecho sigue siendo suyo; con Mayús, \
             vuelve a ser del terminal",
        ));
        ui.checkbox(
            &mut keyboard.copy_on_select,
            tr("Copiar al seleccionar en el terminal"),
        )
        .on_hover_text(tr(
            "Al soltar el ratón tras seleccionar, lo seleccionado se copia al portapapeles",
        ));
        ui.horizontal(|ui| {
            ui.label(tr("Caracteres de palabra (doble clic)"));
            let edit = ui
                .add(
                    egui::TextEdit::singleline(&mut keyboard.word_chars)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(150.0)
                        .char_limit(32),
                )
                .on_hover_text(tr(
                    "Doble clic en el terminal selecciona una palabra: letras, números y estos \
                     caracteres, para coger de una vez rutas, direcciones \
                     (usuario@servidor:/ruta) e IP. Triple clic, la línea entera; arrastrando \
                     después se amplía de palabra en palabra. Si el programa del servidor usa \
                     el ratón, con Mayús",
                ));
            if edit.lost_focus() {
                keyboard.word_chars = keymap::clean_word_chars(&keyboard.word_chars);
            }
            if keyboard.word_chars != keymap::WORD_CHARS
                && ui
                    .small_button(tr("Restablecer"))
                    .on_hover_text(trf!(
                        "De fábrica: {shortcuts}",
                        shortcuts = keymap::WORD_CHARS
                    ))
                    .clicked()
            {
                keyboard.word_chars = keymap::WORD_CHARS.to_string();
            }
        });
    }

    /// La siguiente combinación pulsada, para la acción que la espera.
    fn capture_ui(
        &mut self,
        ctx: &egui::Context,
        capture: Capture,
        keyboard: &mut KeyboardSettings,
    ) {
        let Some(pressed) = take_pressed(ctx) else {
            return;
        };
        let combo = match pressed {
            Pressed::Cancel => {
                self.capture = None;
                self.message = None;
                return;
            }
            Pressed::Combo(combo) => combo,
        };
        let action = capture.action();
        let snippets = self.snippets.get_or_insert_with(snippet_shortcuts);
        match keymap::check_assign(action, &combo, keyboard, snippets) {
            // Se sigue esperando otra.
            Err(e) => self.message = Some((e, Tone::Error)),
            Ok(warning) => {
                let mut list = match capture {
                    Capture::Replace(_) => vec![],
                    Capture::Add(_) => keyboard.shortcuts(action),
                };
                if !list.contains(&combo) {
                    list.push(combo);
                }
                keyboard.set(action, list);
                self.capture = None;
                self.message = Some(match warning {
                    Some(warning) => (warning, Tone::Warning),
                    None => (
                        trf!(
                            "Hecho: «{accion}» con {shortcut}",
                            accion = tr(action.label()),
                            shortcut = combo
                        ),
                        Tone::Done,
                    ),
                });
            }
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        let snippets = self.snippets.get_or_insert_with(snippet_shortcuts).clone();
        let keyboard = &mut settings.keyboard;
        let groups = [
            (tr("En toda la aplicación"), false),
            (tr("En el terminal (con el foco en él)"), true),
        ];
        for (title, in_terminal) in groups {
            ui.add_space(4.0);
            ui.label(RichText::new(title).weak());
            for action in Action::ALL
                .into_iter()
                .filter(|a| a.in_terminal() == in_terminal)
            {
                self.row(ui, action, keyboard, &snippets);
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let changed = Action::ALL.into_iter().any(|a| !keyboard.is_default(a));
            if ui
                .add_enabled(changed, egui::Button::new(tr("Restablecer todos")))
                .on_hover_text(tr("Vuelve a los atajos de fábrica"))
                .clicked()
            {
                keyboard.reset_all();
                self.capture = None;
                self.message = None;
            }
        });
        if let Some((text, tone)) = &self.message {
            let color = match tone {
                Tone::Error => ui.visuals().error_fg_color,
                Tone::Warning => crate::theme::warn_color(),
                Tone::Done => crate::theme::ok_color(),
            };
            ui.colored_label(color, text);
        }
        ui.weak(tr(
            "«Cambiar…» espera la combinación siguiente (Esc cancela); ➕ añade otra a la acción y \
             × la quita. Una combinación que usa el terminal (Ctrl+W, Ctrl+V…) deja de llegarle; \
             pulsada con el Ctrl de la derecha, solo vale con ese Ctrl y con el izquierdo sigue \
             llegando al terminal. Los snippets no pueden usar las que tengan las acciones.",
        ));
    }

    /// Una acción: su nombre, sus combinaciones y los botones para cambiarlas.
    fn row(
        &mut self,
        ui: &mut egui::Ui,
        action: Action,
        keyboard: &mut KeyboardSettings,
        snippets: &[(Shortcut, String)],
    ) {
        let shortcuts = keyboard.shortcuts(action);
        let mut remove = None;
        let mut start = None;
        ui.horizontal(|ui| {
            // El nombre, en una columna de ancho fijo.
            ui.allocate_ui_with_layout(
                egui::vec2(LABEL_WIDTH, ui.spacing().interact_size.y),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(LABEL_WIDTH);
                    ui.add(egui::Label::new(tr(action.label())).truncate());
                },
            );
            // Las combinaciones y los botones, en varias líneas si no caben.
            ui.horizontal_wrapped(|ui| {
                if shortcuts.is_empty() {
                    ui.weak(tr("sin atajo"));
                }
                for (index, shortcut) in shortcuts.iter().enumerate() {
                    if chip(ui, action, shortcut, keyboard, snippets) {
                        remove = Some(index);
                    }
                }
                self.buttons(ui, action, &shortcuts, keyboard, &mut start);
            });
        });
        if let Some(index) = remove {
            let mut list = shortcuts.clone();
            list.remove(index);
            keyboard.set(action, list);
            self.message = None;
        }
        if let Some(capture) = start {
            self.capture = Some(capture);
            self.message = None;
            // Los snippets pueden haber cambiado desde que se leyeron.
            self.snippets = Some(snippet_shortcuts());
            // El foco deja los campos de texto y el terminal: la
            // combinación no debe llegarles.
            ui.memory_mut(|m| m.request_focus(egui::Id::NULL));
        }
    }

    /// «Cambiar…», ➕ y «Restablecer»; o, mientras se espera la
    /// combinación, el aviso y «Cancelar».
    fn buttons(
        &mut self,
        ui: &mut egui::Ui,
        action: Action,
        shortcuts: &[Shortcut],
        keyboard: &mut KeyboardSettings,
        start: &mut Option<Capture>,
    ) {
        if self.capture.is_some_and(|c| c.action() == action) {
            ui.colored_label(
                crate::theme::warn_color(),
                tr("Pulsa la combinación de teclas… (Esc para cancelar)"),
            );
            if ui.small_button(tr("Cancelar")).clicked() {
                self.capture = None;
                self.message = None;
            }
            return;
        }
        if ui
            .small_button(tr("Cambiar…"))
            .on_hover_text(tr("Pulsa después la combinación nueva"))
            .clicked()
        {
            *start = Some(Capture::Replace(action));
        }
        if shortcuts.len() < MAX_PER_ACTION
            && !shortcuts.is_empty()
            && ui
                .small_button("➕")
                .on_hover_text(tr("Añadir otra combinación"))
                .clicked()
        {
            *start = Some(Capture::Add(action));
        }
        if !keyboard.is_default(action)
            && ui
                .small_button(tr("Restablecer"))
                .on_hover_text(trf!(
                    "De fábrica: {shortcuts}",
                    shortcuts = factory_label(action)
                ))
                .clicked()
        {
            keyboard.set(action, action.defaults());
            self.message = None;
        }
    }
}

/// Ancho de la columna con el nombre de la acción.
const LABEL_WIDTH: f32 = 185.0;

/// Una combinación de una acción, con lo que convenga saber de ella y su
/// botón para quitarla. Devuelve si se ha pulsado ese botón.
fn chip(
    ui: &mut egui::Ui,
    action: Action,
    shortcut: &Shortcut,
    keyboard: &KeyboardSettings,
    snippets: &[(Shortcut, String)],
) -> bool {
    let frame = egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(5, 0));
    frame
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.label(RichText::new(shortcut.to_string()).strong());
            // Lo que hace que no funcione o que le quite algo a otro.
            let mut notes = vec![];
            if let Some(other) = keyboard.owner(shortcut, action) {
                notes.push(trf!(
                    "También lo tiene «{accion}»: actúa la primera de la lista",
                    accion = tr(other.label())
                ));
            }
            if let Some((_, name)) = snippets.iter().find(|(s, _)| s == shortcut) {
                notes.push(trf!(
                    "También lo tiene el snippet «{nombre}»",
                    nombre = name
                ));
            }
            // (Las de fábrica son como siempre ha sido: Ctrl+V pega.)
            if !action.defaults().contains(shortcut)
                && let Some(warning) = keymap::warning(action, shortcut)
            {
                notes.push(warning);
            }
            if !notes.is_empty() {
                ui.colored_label(crate::theme::warn_color(), "⚠")
                    .on_hover_text(notes.join("\n"));
            }
            ui.add(egui::Button::new("×").small().frame(false))
                .on_hover_text(tr("Quitar"))
                .clicked()
        })
        .inner
}

/// Las combinaciones de fábrica de una acción, como se enseñan.
fn factory_label(action: Action) -> String {
    let defaults: Vec<String> = action.defaults().iter().map(|s| s.to_string()).collect();
    if defaults.is_empty() {
        tr("sin atajo").to_string()
    } else {
        defaults.join(" · ")
    }
}
