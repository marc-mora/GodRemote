//! Un GodRemote de mentira. Lo compila con `rustc` la prueba
//! `tests/updater.rs`, que hace pasar por versiones distintas al mismo
//! programa: contesta a `--version` como el de verdad y, al abrirse, lo
//! apunta. También hace de instalador de Windows.

use std::io::{Read as _, Write as _};
use std::path::Path;

/// La versión que dice ser y el código con el que acaba al abrirlo, puestos
/// al compilarlo.
const VERSION: &str = env!("PRUEBA_VERSION");
const CODE: &str = env!("PRUEBA_CODIGO");

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => println!("GodRemote {VERSION} · Edición completa · de mentira"),
        // Como una ventana abierta: hasta que se cierra su entrada. En
        // Windows, con el mutex que se le diga, si se le dice alguno.
        Some("--abierto") => {
            #[cfg(windows)]
            if let Some(name) = args.get(1) {
                hold_mutex(name);
            }
            println!("abierto");
            std::io::stdout().flush().unwrap();
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
        }
        // El instalador: apunta sus argumentos, uno por línea, donde se le
        // dice que deje su registro (de una vez, para que nadie lo lea a
        // medias).
        Some("/SILENT") => {
            let log = args.iter().find_map(|arg| arg.strip_prefix("/LOG="));
            let log = Path::new(log.expect("falta /LOG="));
            let part = log.with_extension("part");
            std::fs::write(&part, args.join("\n")).unwrap();
            std::fs::rename(&part, log).unwrap();
        }
        // Se ha abierto: lo apunta en la carpeta de la prueba, que es la
        // primera de las de arriba con ese fichero.
        _ => {
            let me = std::env::current_exe().unwrap();
            let notes = me
                .ancestors()
                .map(|dir| dir.join("abiertos.txt"))
                .find(|path| path.exists())
                .expect("la carpeta de la prueba");
            let mut notes = std::fs::OpenOptions::new()
                .append(true)
                .open(notes)
                .unwrap();
            notes.write_all(format!("{VERSION}\n").as_bytes()).unwrap();
            std::process::exit(CODE.parse().unwrap());
        }
    }
}

/// Crea un mutex con ese nombre, que dura lo que el proceso.
#[cfg(windows)]
fn hold_mutex(name: &str) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(
            attributes: *const std::ffi::c_void,
            owner: i32,
            name: *const u16,
        ) -> *mut std::ffi::c_void;
    }
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: el nombre acaba en nulo y vive durante la llamada.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    assert!(!handle.is_null(), "no se ha podido crear el mutex");
}
