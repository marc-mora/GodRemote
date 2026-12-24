#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;

use godremote::render::{self, Backend, ERRORS_ENV};

fn main() -> ExitCode {
    // Antes que nada, el gancho que deja un informe si GodRemote se cierra
    // solo (véase `godremote::crash`).
    godremote::crash::install();
    // Y dónde está el ejecutable: más tarde puede haber cambiado de nombre
    // (véase `godremote::paths::program`).
    let _ = godremote::paths::program();

    // El idioma, lo siguiente: lo que se enseñe antes del primer fotograma
    // (también el aviso de que no se puede abrir la ventana) ya sale en él.
    let settings = godremote::theme::Settings::load(&godremote::paths::settings_file());
    godremote::i18n::set(godremote::i18n::resolve(settings.language));
    // Y el modo presentación, para que nada salga sin tapar antes del
    // primer fotograma (véase `godremote::mask`).
    godremote::mask::set(settings.presentation);
    godremote::crash::panic_if_asked();

    // La línea de órdenes (destinos, --help…) y, si GodRemote ya está
    // abierto, pasarle a esa ventana los destinos. Un proceso relanzado
    // aquí abajo trae los mismos argumentos: son suyos.
    let relaunched = std::env::var_os(ERRORS_ENV).is_some();
    let startup = match godremote::launch::startup(settings.single_window, relaunched) {
        godremote::launch::Launch::Window(startup) => startup,
        godremote::launch::Launch::Done(code) => return code,
    };

    let plan = render::plan(std::env::var(render::ENV).ok().as_deref());
    let backend = plan[0];
    // (Si la ventana no se abre, el canal entre ventanas ya se ha soltado
    // al volver: el proceso relanzado lo vuelve a abrir.)
    let decorations = !godremote::ui::titlebar::wanted(&settings);
    // Lo que no llegó a borrar un GodRemote que acabó de mala manera.
    godremote::browser::sweep();
    let error = match run(backend, startup, decorations) {
        Ok(()) => {
            // La ventana ya se ha cerrado: es el momento de instalar la
            // versión nueva, si hay una lista. Un proceso relanzado se lo
            // deja al que lo espera (aquí abajo): en Windows, mientras ese
            // siga vivo, el ejecutable está en uso.
            if !relaunched {
                godremote::updater::finish(std::process::id());
            }
            return ExitCode::SUCCESS;
        }
        Err(error) => format!("{}: {error}", backend.label()),
    };
    eprintln!("No se pudo abrir la ventana con {error}");
    let mut errors = std::env::var(ERRORS_ENV).unwrap_or_default();
    if !errors.is_empty() {
        errors.push('\n');
    }
    errors.push_str(&error);

    // La ventana solo se puede intentar crear una vez por proceso: el
    // siguiente motor se prueba en un proceso nuevo, y este espera por él.
    let rest = &plan[1..];
    if !rest.is_empty()
        && let Ok(program) = godremote::paths::program()
    {
        let child = std::process::Command::new(program)
            .args(std::env::args_os().skip(1))
            .env(render::ENV, render::remaining(rest))
            .env(ERRORS_ENV, &errors)
            .spawn();
        if let Ok(mut child) = child
            && let Ok(status) = child.wait()
        {
            // Lo mismo que arriba, por la ventana que tenía él.
            godremote::updater::finish(child.id());
            return ExitCode::from(status.code().unwrap_or(1).clamp(0, 255) as u8);
        }
    }

    // Nada ha funcionado: que al menos se vea por qué (el ejecutable de
    // Windows no tiene consola).
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("GodRemote")
        .set_description(godremote::trf!(
            "GodRemote no ha podido abrir su ventana: este equipo no ofrece \
             ningún modo de dibujo que sirva.\n\n{errors}",
            errors
        ))
        .show();
    ExitCode::FAILURE
}

/// `decorations`: con la barra de título del sistema (sin ella, la hace la
/// propia aplicación: véase `ui::titlebar`).
fn run(backend: Backend, startup: godremote::launch::Startup, decorations: bool) -> eframe::Result {
    // Mientras dure, el instalador de Windows sabe que GodRemote está
    // abierto.
    let _open = godremote::running::announce();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .thread_name("godremote-net")
        .build()
        .expect("no se pudo crear el runtime de red");

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("GodRemote")
        .with_app_id("godremote")
        .with_inner_size(godremote::ui::main_window::FIRST_SIZE)
        .with_min_inner_size(godremote::ui::main_window::MIN_SIZE)
        .with_decorations(decorations);
    // Icono de la ventana (en macOS manda el del paquete de la aplicación).
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icono-256.png")) {
        viewport = viewport.with_icon(icon);
    }
    // Como se dejó la última vez.
    viewport = godremote::ui::main_window::restored(viewport);
    let options = eframe::NativeOptions {
        viewport,
        renderer: match backend {
            #[cfg(windows)]
            Backend::DirectX => eframe::Renderer::Wgpu,
            _ => eframe::Renderer::Glow,
        },
        ..Default::default()
    };
    eframe::run_native(
        "GodRemote",
        options,
        Box::new(move |cc| {
            Ok(Box::new(
                godremote::ui::App::new(cc, runtime).with_launch(startup),
            ))
        }),
    )
}
