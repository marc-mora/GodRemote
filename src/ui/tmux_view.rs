//! tmux integrado, en la interfaz: el selector de sesiones dentro de la
//! pestaña, lo que enseña la cabecera del terminal y las filas de la ficha
//! del equipo y de la carpeta. La lógica está en `crate::tmux`.

use egui::{Key, Pos2, Rect, RichText};

use crate::i18n::tr;
use crate::mask;
use crate::ssh::Waker;
use crate::terminal::TerminalView;
use crate::tmux::{Choice, Listed, MAX_NAME, Mode, Row, TabState};
use crate::trf;
use crate::ui::util::masked_field;

/// Explicación de la opción, para la ficha.
const HELP: &str = crate::mark!(
    "Con tmux en el servidor, la pestaña entra en una sesión de tmux en lugar de en una shell \
     suelta: si se corta la red, al reconectar vuelve a la misma sesión, con lo que tuviera en \
     marcha. «Preguntar» enseña al conectar las sesiones que hay; «Siempre» entra directamente \
     en la indicada (y la crea si no existe). Las órdenes al conectar solo se envían cuando la \
     sesión se acaba de crear."
);

/// Lo que ha decidido el usuario en el selector en este fotograma.
#[derive(Default)]
pub struct Picked {
    pub choice: Option<Choice>,
    /// El teclado debe volver al terminal.
    pub refocus: bool,
}

/// «1 ventana · libre · creada hace 2 h».
fn details(session: &Listed, now: i64) -> String {
    let windows = match session.windows {
        1 => tr("1 ventana").to_string(),
        n => trf!("{n} ventanas", n),
    };
    let attached = match session.attached {
        0 => tr("libre").to_string(),
        1 => tr("en uso").to_string(),
        n => trf!("en uso por {n}", n),
    };
    let mut out = format!("{windows} · {attached}");
    if let Some(created) = session.created {
        out.push_str(" · ");
        out.push_str(&trf!(
            "creada {when}",
            when = crate::cmd_history::ago(created, now)
        ));
    }
    out
}

/// El selector de sesiones de tmux, sobre el terminal. Con el teclado:
/// flechas para elegir, Intro para entrar, Escape para seguir sin tmux (o
/// para cancelar, si se cambia de sesión).
pub fn picker(ui: &mut egui::Ui, rect: Rect, state: &mut TabState, has_focus: bool) -> Picked {
    let mut out = Picked::default();
    let Some(picker) = &mut state.picker else {
        return out;
    };
    let field_id = ui.scope_id().with("tmux_new_name");
    let field_focused = ui.memory(|m| m.has_focus(field_id));
    // Las teclas son del selector si el teclado está en este terminal (en
    // la vista dividida puede haber varios selectores a la vez).
    let (up, down, enter, escape) = if has_focus || field_focused {
        ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
            )
        })
    } else {
        (false, false, false, false)
    };
    let before = picker.selected_row();
    if up {
        picker.step(false);
    }
    if down {
        picker.step(true);
    }
    let mut row = picker.selected_row();
    let moved = row != before;
    // En «sesión nueva» se escribe directamente su nombre; al salir de
    // ella, el teclado vuelve al terminal.
    if row == Row::New && !field_focused && (moved || !picker.focused) {
        ui.memory_mut(|m| m.request_focus(field_id));
    }
    picker.focused = true;
    if row != Row::New && field_focused {
        ui.memory_mut(|m| m.surrender_focus(field_id));
        out.refocus = true;
    }
    let mut chosen = enter.then_some(row);
    let mut cancel = false;
    if escape {
        if picker.switching {
            cancel = true;
        } else {
            chosen = Some(Row::NoTmux);
        }
    }

    let now = chrono::Utc::now().timestamp();
    let width = 560.0_f32.min(rect.width() - 24.0).max(220.0);
    let rows = picker.rows();
    egui::Area::new(ui.scope_id().with("tmux_picker"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(
            rect.center().x - width / 2.0,
            rect.top() + (rect.height() * 0.12).min(60.0),
        ))
        .show(ui.ctx(), |ui| {
            egui::Frame::window(ui.style()).show(ui, |ui| {
                ui.set_width(width);
                ui.strong(if picker.switching {
                    tr("Cambiar a otra sesión de tmux")
                } else {
                    tr("Sesiones de tmux del servidor")
                });
                if picker.sessions.is_empty() {
                    ui.weak(tr("El servidor no tiene ninguna sesión de tmux abierta."));
                }
                egui::ScrollArea::vertical()
                    .max_height((rect.height() * 0.45).clamp(80.0, 280.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (i, session) in picker.sessions.iter().enumerate() {
                            let mut about = details(session, now);
                            let here = session.name.is_some() && session.name == picker.current;
                            if here {
                                about.push_str(&format!("   {}", tr("(esta pestaña)")));
                            }
                            // El nombre resalta; lo demás, más apagado.
                            let mut text = egui::text::LayoutJob::default();
                            let usable = session.name.is_some();
                            let name = RichText::new(format!("{}   ", mask::names(&session.shown)));
                            let name = if usable { name.strong() } else { name.weak() };
                            for part in [name, RichText::new(about).weak()] {
                                part.append_to(
                                    &mut text,
                                    ui.style(),
                                    egui::FontSelection::Default,
                                    egui::Align::Center,
                                );
                            }
                            if !usable {
                                ui.add_enabled(false, egui::Button::selectable(false, text))
                                    .on_disabled_hover_text(tr(
                                        "Su nombre lleva caracteres que GodRemote no pone en una \
                                     orden (solo letras sin acentos, cifras, «_», «-» y «.»): \
                                     no se puede elegir desde aquí",
                                    ));
                                continue;
                            }
                            let selected = row == Row::Session(i);
                            let response = ui.selectable_label(selected, text);
                            if selected && moved {
                                response.scroll_to_me(None);
                            }
                            if response.clicked() {
                                chosen = Some(Row::Session(i));
                            }
                        }
                    });
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(row == Row::New, tr("➕ Nueva sesión:"))
                        .clicked()
                    {
                        ui.memory_mut(|m| m.request_focus(field_id));
                    }
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut picker.new_name)
                            .id(field_id)
                            .char_limit(MAX_NAME)
                            .desired_width(180.0),
                    );
                    if field.changed() {
                        picker.error = None;
                    }
                    if field.gained_focus() || field.changed() {
                        if let Some(at) = rows.iter().position(|r| *r == Row::New) {
                            picker.selected = at;
                        }
                        row = Row::New;
                    }
                    if ui.button(tr("Crear y entrar")).clicked() {
                        chosen = Some(Row::New);
                    }
                });
                if let Some(error) = &picker.error {
                    ui.colored_label(ui.visuals().error_fg_color, mask::foreign(error));
                }
                if !picker.switching
                    && ui
                        .selectable_label(row == Row::NoTmux, tr("Sin tmux: la shell normal"))
                        .clicked()
                {
                    chosen = Some(Row::NoTmux);
                }
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if picker.switching && ui.button(tr("Cancelar")).clicked() {
                        cancel = true;
                    }
                    ui.weak(if picker.switching {
                        tr("⬆⬇ elegir · Intro entrar · Esc cancela")
                    } else {
                        tr("⬆⬇ elegir · Intro entrar · Esc sin tmux")
                    });
                });
            });
        });
    if let Some(row) = chosen {
        out.choice = picker.choice_for(row);
    }
    if cancel {
        state.picker = None;
        out.refocus = true;
    }
    out
}

/// En la cabecera del terminal: «tmux: nombre», con un menú para soltar la
/// sesión o cambiar a otra (la cabecera ya va llena: un botón y no dos).
/// Devuelve `true` si se ha pedido soltar la sesión (cerrar la pestaña
/// dejándola viva en el servidor).
pub fn header(
    ui: &mut egui::Ui,
    term: &mut TerminalView,
    rt: &tokio::runtime::Handle,
    waker: &Waker,
) -> bool {
    let Some(name) = term.tmux.session.clone() else {
        return false;
    };
    let label = RichText::new(format!("tmux: {}", mask::names(&name))).strong();
    let hover = tr(
        "Esta pestaña está en esa sesión de tmux del servidor: al reconectar vuelve a ella, con \
         lo que tuviera en marcha",
    );
    if !term.is_connected() {
        ui.label(label).on_hover_text(hover);
        return false;
    }
    let busy = term.tmux.busy();
    let mut detach = false;
    let mut switch = false;
    ui.menu_button(label, |ui| {
        ui.set_max_width(300.0);
        // (Sin justificar: en un menú el texto se repartiría a lo ancho.)
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.weak(hover)
        });
        ui.separator();
        if ui
            .button(tr("Soltar la sesión"))
            .on_hover_text(tr(
                "Cierra la pestaña y deja la sesión de tmux viva en el servidor, con lo que \
                 tenga en marcha",
            ))
            .clicked()
        {
            detach = true;
            ui.close();
        }
        let known = term.tmux.client.is_some();
        let button = ui.add_enabled(known && !busy, egui::Button::new(tr("Cambiar de sesión…")));
        let button = if known {
            button.on_hover_text(tr(
                "Pasar esta pestaña a otra sesión de tmux del servidor, o a una nueva",
            ))
        } else {
            button.on_disabled_hover_text(tr(
                "El servidor no ha dicho en qué terminal está el cliente de tmux",
            ))
        };
        if button.clicked() {
            switch = true;
            ui.close();
        }
    });
    if switch {
        term.tmux.start_switch(rt, waker.clone(), term.ssh.as_ref());
    }
    if busy && term.tmux.picker.is_none() {
        ui.spinner();
    }
    detach
}

/// Elegir el modo: lista desplegable y, con «Siempre», el nombre. `none`
/// es cómo se llama «sin valor propio», si se distingue de «No».
fn mode_ui(ui: &mut egui::Ui, salt: &str, mode: &mut Option<Mode>, none: Option<String>) {
    let short = |m: &Mode| match m {
        Mode::Off => tr("No").to_string(),
        Mode::Ask => tr("Preguntar al conectar").to_string(),
        Mode::Always(_) => tr("Siempre esta sesión:").to_string(),
    };
    let current = match (&*mode, &none) {
        (None, Some(label)) => label.clone(),
        (None, None) => short(&Mode::Off),
        (Some(m), _) => short(m),
    };
    let previous = match &*mode {
        Some(Mode::Always(name)) => name.clone(),
        _ => "godremote".to_string(),
    };
    egui::ComboBox::from_id_salt(salt)
        .selected_text(current)
        .width(if none.is_some() { 230.0 } else { 160.0 })
        .show_ui(ui, |ui| {
            if let Some(label) = &none {
                ui.selectable_value(mode, None, label);
            }
            // Sin carpeta que dé un valor, «No» es no tener valor propio.
            let off = if none.is_some() {
                Some(Mode::Off)
            } else {
                None
            };
            ui.selectable_value(mode, off, short(&Mode::Off));
            ui.selectable_value(mode, Some(Mode::Ask), short(&Mode::Ask));
            let always = matches!(mode, Some(Mode::Always(_)));
            if ui
                .selectable_label(always, short(&Mode::Always(String::new())))
                .clicked()
                && !always
            {
                *mode = Some(Mode::Always(previous));
            }
        });
    if let Some(Mode::Always(name)) = mode {
        masked_field(ui, name, mask::names, |field| {
            field
                .char_limit(MAX_NAME)
                .hint_text(tr("nombre"))
                .desired_width(120.0)
        });
    }
}

/// Fila de tmux en la ficha de un equipo SSH (sección del terminal).
/// `inherited`: lo que le daría su carpeta.
pub fn session_ui(ui: &mut egui::Ui, mode: &mut Option<Mode>, inherited: Option<&(String, Mode)>) {
    ui.horizontal(|ui| {
        ui.label("tmux").on_hover_text(tr(HELP));
        let none = inherited.map(|(folder, m)| {
            trf!(
                "Como su carpeta «{folder}»: {mode}",
                folder = mask::folder(folder),
                mode = mask::names(&m.label())
            )
        });
        mode_ui(ui, "session_tmux", mode, none);
    });
}

/// Fila de tmux en la ficha de una carpeta.
pub fn folder_ui(ui: &mut egui::Ui, mode: &mut Option<Mode>) {
    ui.horizontal(|ui| {
        ui.label(tr("tmux en sus equipos SSH"))
            .on_hover_text(tr(HELP));
        mode_ui(ui, "folder_tmux", mode, Some(tr("Sin definir").to_string()));
    });
}
