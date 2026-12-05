//! Los apartados de la ventana de ajustes que se pintan aquí mismo (los
//! demás los pinta cada módulo: el teclado, el menú, el baúl…).

use super::{ProxyVault, SettingsRequest};
use crate::highlight::{Highlight, HlColor, MAX_RULES, Rule};
use crate::i18n::tr;
use crate::theme::{Rgb, Settings};
use crate::trf;
use crate::ui::number::Number;

/// Proxy por el que salen las conexiones.
pub(super) fn proxy_section(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    vault: ProxyVault,
    password: &mut String,
    request: &mut SettingsRequest,
) {
    use crate::proxy::ProxyKind;
    ui.strong(tr("Proxy de salida"));
    let proxy = &mut settings.proxy;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("proxy_kind")
            .selected_text(tr(proxy.kind.label()))
            .width(130.0)
            .show_ui(ui, |ui| {
                for kind in ProxyKind::ALL {
                    ui.selectable_value(&mut proxy.kind, kind, tr(kind.label()));
                }
            });
        ui.add_enabled_ui(proxy.kind != ProxyKind::None, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut proxy.host)
                    .desired_width(200.0)
                    .hint_text(tr("servidor del proxy")),
            );
            ui.add(Number::new(&mut proxy.port).range(1..=65535));
        });
    });
    if proxy.kind != ProxyKind::None {
        ui.horizontal(|ui| {
            ui.label(tr("Usuario"));
            ui.add(
                egui::TextEdit::singleline(&mut proxy.username)
                    .desired_width(120.0)
                    .hint_text(tr("opcional")),
            );
            ui.label(tr("Contraseña"));
            ui.add_enabled(
                vault.open,
                egui::TextEdit::singleline(password)
                    .password(true)
                    .desired_width(120.0)
                    .hint_text(if vault.stored {
                        tr("guardada")
                    } else {
                        tr("sin guardar")
                    }),
            )
            .on_disabled_hover_text(tr("Se guarda en el baúl: desbloquéalo para cambiarla"));
            if ui
                .add_enabled(
                    vault.open && !password.is_empty(),
                    egui::Button::new(tr("Guardar")),
                )
                .clicked()
            {
                request.proxy_password = Some(std::mem::take(password));
            }
            if vault.open && vault.stored && ui.button(tr("Quitar")).clicked() {
                request.proxy_password = Some(String::new());
            }
        });
        ui.horizontal(|ui| {
            ui.label(tr("Sin proxy para"));
            ui.add(
                egui::TextEdit::singleline(&mut proxy.exceptions)
                    .desired_width(330.0)
                    .hint_text(tr("por ejemplo: .interno, 10., 192.168.")),
            )
            .on_hover_text(tr(
                "Separados por comas: un nombre exacto, un final de dominio (.interno) o un \
                 comienzo de dirección (10.)",
            ));
        });
        if !proxy.username.trim().is_empty() && !vault.open {
            ui.colored_label(
                crate::theme::warn_color(),
                tr("Con el baúl bloqueado no se puede entregar la contraseña al proxy."),
            );
        }
    }
    ui.weak(if crate::HAS_FTP {
        tr(
            "Por él pasa la primera conexión hacia cada equipo (SSH, SFTP, FTP, Telnet, VNC y \
             RDP integrado; también el primer salto y los túneles del gestor). Las direcciones \
             de este mismo equipo nunca pasan por el proxy, y cada equipo puede pedir conexión \
             directa en su ficha.",
        )
    } else {
        tr(
            "Por él pasa la primera conexión hacia cada equipo (SSH, SFTP, Telnet, VNC y RDP \
             integrado; también el primer salto y los túneles del gestor). Las direcciones de \
             este mismo equipo nunca pasan por el proxy, y cada equipo puede pedir conexión \
             directa en su ficha.",
        )
    });
}

/// Shell que abren los terminales locales.
pub(super) fn local_shell_section(ui: &mut egui::Ui, settings: &mut Settings) {
    ui.strong(tr("Terminal local"));
    ui.horizontal(|ui| {
        ui.label(tr("Shell"));
        ui.add(
            egui::TextEdit::singleline(&mut settings.local_shell)
                .desired_width(280.0)
                .hint_text(tr("la habitual del sistema")),
        )
        .on_hover_text(tr(
            "Programa y argumentos, por ejemplo «pwsh.exe -NoLogo» o «wsl.exe -d Ubuntu». \
             Una ruta con espacios va entre comillas",
        ));
        ui.menu_button(tr("Elegir…"), |ui| {
            if ui.button(tr("La habitual del sistema")).clicked() {
                settings.local_shell.clear();
                ui.close();
            }
            for shell in crate::shells::detect() {
                if ui
                    .button(&shell.name)
                    .on_hover_text(&shell.command)
                    .clicked()
                {
                    settings.local_shell = shell.command;
                    ui.close();
                }
            }
        });
    });
    ui.weak(tr(
        "Es la que abre el botón «Terminal local»; su flecha permite abrir cualquiera de las \
         otras para una sola pestaña.",
    ));
}

/// Dónde se muestran las aplicaciones gráficas (X11).
pub(super) fn x_server_section(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    request: &mut SettingsRequest,
) {
    ui.strong(tr("Aplicaciones gráficas (X11)"));
    let x = &mut settings.x_server;
    ui.radio_value(
        &mut x.embedded,
        true,
        tr("Servidor X integrado de GodRemote"),
    )
    .on_hover_text(tr("No hace falta instalar nada: VcXsrv, Xming ni XQuartz"));
    ui.radio_value(
        &mut x.embedded,
        false,
        tr("Servidor X del sistema (el escritorio de Linux, VcXsrv, Xming, XQuartz…)"),
    );
    ui.add_enabled_ui(x.embedded, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Aplicaciones:"));
            ui.radio_value(&mut x.windows, false, tr("en una pestaña"));
            let loose = tr("cada una en su ventana (experimental)");
            ui.radio_value(&mut x.windows, true, loose)
                .on_hover_text(tr(
                    "Cada ventana de las aplicaciones remotas sale como una ventana más del \
                 sistema, con su marco. Solo se ha probado en Linux con X11 y no está \
                 disponible en Wayland (allí siguen en la pestaña); el cambio vale para la \
                 próxima vez que arranque el servidor X (al cerrar su pestaña se para)",
                ));
        });
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut x.listen_local,
                tr("Aceptar también programas de este equipo"),
            )
            .on_hover_text(tr(
                "El servidor escucha en 127.0.0.1 y cualquier programa de este equipo puede \
                 conectarse sin contraseña (por ejemplo, desde WSL). La pestaña «Servidor X» \
                 indica el valor de DISPLAY",
            ));
            if ui
                .button(tr("Abrir su pestaña"))
                .on_hover_text(tr("Arranca el servidor X integrado y muestra su pantalla"))
                .clicked()
            {
                request.open_x_server = true;
            }
        });
    });
    ui.weak(tr(
        "El servidor integrado se usa con las sesiones SSH que tengan marcado «Reenviar \
         aplicaciones gráficas (X11)» y arranca con la primera aplicación. Sirve para las \
         aplicaciones clásicas y para las de GTK, Qt, Tk, Motif y Java; lo que necesite \
         OpenGL (GLX) u otras extensiones que no tiene necesita el servidor X del sistema. \
         El cambio afecta a las conexiones nuevas.",
    ));
}

/// Palabras resaltadas y enlaces del terminal.
pub(super) fn highlight_section(ui: &mut egui::Ui, highlight: &mut Highlight) {
    ui.strong(tr("Terminal: enlaces y palabras resaltadas"));
    ui.checkbox(
        &mut highlight.links,
        tr("Reconocer las direcciones web (se abren con Ctrl+clic o con el botón derecho)"),
    );
    ui.checkbox(
        &mut highlight.enabled,
        tr("Resaltar estas palabras con su color"),
    )
    .on_hover_text(tr(
        "Solo palabras enteras, sin distinguir mayúsculas, y solo en el texto que el servidor \
         no haya coloreado ya",
    ));
    let mut remove = None;
    ui.add_enabled_ui(highlight.enabled, |ui| {
        for (index, rule) in highlight.rules.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("highlight_color", index))
                    .selected_text(rule.color.label())
                    .width(86.0)
                    .show_ui(ui, |ui| {
                        for (color, label) in HlColor::THEMED {
                            ui.selectable_value(&mut rule.color, color, tr(label));
                        }
                        let custom = matches!(rule.color, HlColor::Custom(_));
                        if ui.selectable_label(custom, tr("Propio")).clicked() && !custom {
                            rule.color = HlColor::Custom(Rgb::hex(0xff8800));
                        }
                    });
                // Muestra del color: los del tema, tal como se verán.
                match &mut rule.color {
                    HlColor::Custom(rgb) => {
                        ui.color_edit_button_srgb(&mut rgb.0);
                    }
                    themed => {
                        let color = themed.resolve(&crate::theme::terminal_palette());
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect.shrink(2.0), 3.0, color);
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut rule.words)
                        .desired_width(330.0)
                        .hint_text(tr("palabras o frases separadas por comas")),
                );
                if ui
                    .button("🗑")
                    .on_hover_text(tr("Quitar esta regla"))
                    .clicked()
                {
                    remove = Some(index);
                }
            });
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    highlight.rules.len() < MAX_RULES,
                    egui::Button::new(tr("➕ Añadir regla")),
                )
                .clicked()
            {
                highlight.rules.push(Rule::new("", HlColor::Cyan));
            }
            if ui
                .button(tr("Restablecer"))
                .on_hover_text(tr(
                    "Vuelve a las reglas de fábrica: errores, avisos y aciertos",
                ))
                .clicked()
            {
                highlight.rules = Highlight::default_rules();
            }
        });
    });
    if let Some(index) = remove {
        highlight.rules.remove(index);
    }
    ui.weak(tr(
        "Si dos reglas chocan gana la que va antes. Los colores con nombre salen de la paleta \
         ANSI del tema, así que cambian con él.",
    ));
}

/// Registro de las sesiones de terminal en ficheros.
pub(super) fn log_section(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    request: &mut SettingsRequest,
) {
    ui.strong(tr("Registro de sesiones"));
    ui.checkbox(
        &mut settings.log.always,
        tr("Guardar siempre en un fichero lo que muestran los terminales"),
    )
    .on_hover_text(tr(
        "Sin marcar, cada terminal se registra solo si pulsas su botón «Registrar»",
    ));
    ui.checkbox(
        &mut settings.log.timestamps,
        tr("Anteponer la hora a cada línea"),
    );
    ui.checkbox(
        &mut settings.log.record_always,
        tr("Grabar siempre las sesiones con sus tiempos, para reproducirlas (.cast)"),
    )
    .on_hover_text(tr(
        "Formato asciicast, el de asciinema, en la misma carpeta. Sin marcar, cada terminal \
         se graba solo si pulsas su botón «Grabar»",
    ));
    ui.horizontal(|ui| {
        ui.label(tr("Carpeta"));
        ui.add(
            egui::TextEdit::singleline(&mut settings.log.folder)
                .desired_width(300.0)
                .hint_text(crate::paths::logs_dir().display().to_string()),
        );
        if ui
            .button("📂")
            .on_hover_text(tr("Elegir carpeta"))
            .clicked()
            && let Some(dir) = rfd::FileDialog::new()
                .set_title(tr("Carpeta de los registros"))
                .pick_folder()
        {
            settings.log.folder = dir.display().to_string();
        }
        if ui
            .button(tr("Abrir"))
            .on_hover_text(tr("Ver los registros guardados"))
            .clicked()
        {
            request.open_folder = Some(settings.log.dir());
        }
    });
    ui.weak(tr(
        "Los registros son texto sin colores ni secuencias de escape; las grabaciones lo \
         guardan todo, con sus tiempos, y se reproducen desde «Herramientas». Unos y otras \
         contienen todo lo que aparece en pantalla (no lo que se teclea sin eco): cuidado \
         con las contraseñas que se muestren.",
    ));
}

/// Cliente RDP y, ligada a él, la versión de la librería SSH.
pub(super) fn rdp_section(ui: &mut egui::Ui, settings: &mut Settings) {
    ui.strong(tr("Escritorio remoto (RDP) y librería SSH"));
    let edition = if crate::HAS_EMBEDDED_RDP {
        tr("Edición completa")
    } else {
        tr("Edición SSH reforzada")
    };
    ui.label(trf!(
        "{edition} · librería SSH russh {version}",
        edition,
        version = crate::RUSSH_VERSION
    ));
    if crate::HAS_EMBEDDED_RDP {
        ui.checkbox(
            &mut settings.rdp_embedded,
            tr("Usar el cliente RDP integrado (en una pestaña)"),
        )
        .on_hover_text(tr(
            "Desmarcado, todas las sesiones RDP se abren con el cliente externo del sistema",
        ));
        if !settings.rdp_embedded {
            ui.weak(trf!(
                "Las sesiones RDP se abrirán con {client}.",
                client = crate::rdp::client_description()
            ));
        }
        ui.weak(tr(
            "El cliente RDP integrado obliga hoy a compilar con una versión de la librería SSH \
             anterior a la última (le faltan varios endurecimientos frente a servidores \
             maliciosos). Eso se decide al compilar: este interruptor elige qué cliente RDP se \
             usa, pero no cambia la librería. Si prefieres la librería SSH más reciente, usa la \
             edición «SSH reforzada» (GodRemote-ssh-reforzado), que no trae RDP integrado.",
        ));
        crate::ui::desktop_view::keyboard_setting(
            ui,
            &mut settings.rdp_keyboard,
            settings.rdp_embedded,
        );
    } else {
        let mut off = false;
        ui.add_enabled(
            false,
            egui::Checkbox::new(
                &mut off,
                tr("Usar el cliente RDP integrado (en una pestaña)"),
            ),
        );
        ui.weak(trf!(
            "Esta edición lleva la librería SSH más reciente y, a cambio, no incluye el cliente \
             RDP integrado: las sesiones RDP se abren con {client}. Si lo necesitas en una pestaña \
             (o RDP a través de saltos SSH), usa la edición completa (GodRemote).",
            client = crate::rdp::client_description()
        ));
    }
}

/// Idioma de la interfaz. Los nombres de los idiomas van en su propio idioma,
/// para que se encuentren aunque no se entienda el que está puesto.
pub(super) fn language_ui(ui: &mut egui::Ui, language: &mut crate::i18n::Language) {
    use crate::i18n::Language;
    ui.horizontal(|ui| {
        ui.strong(tr("Idioma"));
        let label = |choice: Language| match choice {
            Language::Auto => tr("Automático (el del sistema)"),
            Language::Spanish => "Español",
            Language::English => "English",
        };
        egui::ComboBox::from_id_salt("interface_language")
            .selected_text(label(*language))
            .show_ui(ui, |ui| {
                for choice in [Language::Auto, Language::Spanish, Language::English] {
                    ui.selectable_value(language, choice, label(choice));
                }
            })
            .response
            .on_hover_text(tr(
                "En automático se usa el español si el sistema está en español y, si no, el inglés",
            ));
    });
}
