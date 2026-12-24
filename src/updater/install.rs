//! Poner la versión nueva en el sitio de la que hay.
//!
//! Se hace con la ventana ya cerrada, y siempre igual: primero todo lo que
//! puede fallar (comprobar el paquete, sacar el programa, ver que funciona
//! en este equipo) sin tocar lo que hay, y al final el cambio, que es
//! cuestión de un par de `rename`. Si algo sale mal, lo que había sigue en
//! su sitio o vuelve a él. El programa anterior queda apartado con otro
//! nombre hasta que el nuevo arranca bien.
//!
//! Con el instalador de Windows es él quien cambia los ficheros: aquí solo
//! se lanza.

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use super::archive;
use super::fetch::hex;
use super::manifest::{Kind, Package};
use super::origin::{Origin, PROGRAM, bundle_of};
use super::trouble::{Failure, Trouble};
use crate::i18n::Lang;

/// Lo que puede tardar el programa nuevo en decir su versión (la primera
/// vez, un antivirus puede entretenerse con él).
const ANSWER: Duration = Duration::from_secs(60);
/// Lo que pueden tardar las herramientas de macOS (copiar la aplicación…).
const TOOL: Duration = Duration::from_secs(300);
/// Cuánto se vigila el programa nuevo recién abierto.
const WATCH: Duration = Duration::from_secs(8);

/// Lo que hay que instalar, y dónde.
pub struct Job<'a> {
    pub origin: &'a Origin,
    /// El ejecutable que se cambia.
    pub program: &'a Path,
    pub version: &'a str,
    /// El paquete, tal como lo describe el fichero firmado…
    pub package: &'a Package,
    /// … y dónde está.
    pub file: &'a Path,
    /// Hay que volver a abrir GodRemote al acabar.
    pub reopen: bool,
    /// Dónde deja su registro el instalador de Windows.
    pub log: &'a Path,
}

/// Cómo ha quedado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// La versión nueva ya está en su sitio, y la de antes, aquí.
    Replaced(PathBuf),
    /// El instalador de Windows está en marcha: también vuelve a abrir
    /// GodRemote, si se le ha pedido.
    HandedOver,
}

/// Instala lo que dice `job`. Si da un error, todo sigue como estaba.
pub fn install(job: &Job) -> Result<Done, Failure> {
    match job.origin {
        Origin::Installer => {
            run_installer(job, crate::i18n::current())?;
            Ok(Done::HandedOver)
        }
        Origin::Portable(_) => replace_program(job).map(Done::Replaced),
        Origin::Bundle(bundle) => {
            replace_bundle(job, bundle, &Tools::default()).map(Done::Replaced)
        }
        // El `.deb` lo instala el administrador.
        Origin::Deb => Err(Failure::new(Trouble::Folder, "")),
    }
}

// --- El paquete ----------------------------------------------------------------

/// Comprueba que lo que hay en `file` es lo que dice la firma. Deja el
/// fichero otra vez al principio.
fn verify(file: &mut std::fs::File, package: &Package) -> Result<(), Failure> {
    use sha2::Digest as _;
    let unreadable = |e: std::io::Error| Failure::new(Trouble::Damaged, e.to_string());
    let mut hash = sha2::Sha256::new();
    let mut chunk = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        match file.read(&mut chunk).map_err(unreadable)? {
            0 => break,
            n => {
                size += n as u64;
                hash.update(&chunk[..n]);
            }
        }
    }
    file.rewind().map_err(unreadable)?;
    if size == package.size && hex(&hash.finalize()) == package.sha256 {
        Ok(())
    } else {
        Err(Failure::new(Trouble::Damaged, "SHA-256"))
    }
}

/// ¿Está ese paquete en `path`, entero y como dice la firma?
pub fn is_downloaded(path: &Path, package: &Package) -> bool {
    std::fs::File::open(path).is_ok_and(|mut file| verify(&mut file, package).is_ok())
}

/// Abre el paquete de forma que nadie lo pueda cambiar mientras se usa (en
/// Windows; en los demás sistemas eso no existe) y lo comprueba.
fn open_verified(path: &Path, package: &Package) -> Result<std::fs::File, Failure> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    let mut file = options
        .open(path)
        .map_err(|e| Failure::new(Trouble::Damaged, e.to_string()))?;
    verify(&mut file, package)?;
    Ok(file)
}

// --- El instalador de Windows ----------------------------------------------------

/// Con qué parámetros se llama al instalador (véase
/// `empaquetado/windows/instalador.iss`).
///
/// Se ve lo que hace (`/SILENT`, no `/VERYSILENT`) y, si algo le impide
/// seguir, lo pregunta: nunca `/SUPPRESSMSGBOXES`, que contestaría por su
/// cuenta. Tampoco cierra nada él: GodRemote ya está cerrado.
fn installer_arguments(job: &Job, lang: Lang) -> Vec<std::ffi::OsString> {
    let mut arguments: Vec<std::ffi::OsString> = vec![
        "/SILENT".into(),
        "/NORESTART".into(),
        "/NOCLOSEAPPLICATIONS".into(),
        match lang {
            Lang::Es => "/LANG=es",
            Lang::En => "/LANG=en",
        }
        .into(),
    ];
    if job.reopen {
        arguments.push("/REABRIR=1".into());
    }
    let mut log = std::ffi::OsString::from("/LOG=");
    log.push(job.log);
    arguments.push(log);
    arguments
}

fn run_installer(job: &Job, lang: Lang) -> Result<(), Failure> {
    let _held = open_verified(job.file, job.package)?;
    // (El registro de la vez anterior no debe pasar por el de esta.)
    let _ = std::fs::remove_file(job.log);
    let mut command = Command::new(job.file);
    command
        .args(installer_arguments(job, lang))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    retry_busy(|| command.spawn())
        .map(|_| ())
        .map_err(|e| Failure::new(Trouble::Launch, e.to_string()))
}

/// Lo que cuenta el registro del instalador: si ha terminado y, si no lo ha
/// conseguido, lo último que dijo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallerLog {
    pub finished: bool,
    pub message: String,
}

/// Lee el registro del instalador (`/LOG=`). `None` si no lo hay.
pub fn read_installer_log(path: &Path) -> Option<InstallerLog> {
    let mut data = Vec::new();
    // (Lo que interesa está al final, y el registro no llega a tanto.)
    std::fs::File::open(path)
        .ok()?
        .take(4 * 1024 * 1024)
        .read_to_end(&mut data)
        .ok()?;
    let text = String::from_utf8_lossy(&data);
    Some(installer_log(text.trim_start_matches('\u{feff}')))
}

/// Cada línea empieza por la fecha y la hora; las que siguen a un mensaje de
/// varias empiezan por espacios.
fn installer_log(text: &str) -> InstallerLog {
    let mut message = Vec::new();
    let mut inside = false;
    let mut finished = false;
    for line in text.lines() {
        if line.starts_with(|c: char| c.is_ascii_digit()) {
            inside = ["Message box (", "Exception message:"]
                .iter()
                .any(|mark| line.contains(mark));
            if inside {
                message.clear();
            }
            finished = line.trim_end().ends_with("Log closed.");
        } else if inside && !line.trim().is_empty() {
            message.push(line.trim().to_string());
        }
    }
    InstallerLog {
        finished,
        message: message.join(" "),
    }
}

// --- El ejecutable suelto ----------------------------------------------------------

/// El nombre con el que se deja algo al lado del programa: `GodRemote.nuevo`
/// o, en Windows, `GodRemote.nuevo.exe`.
fn beside(program: &Path, tag: &str) -> PathBuf {
    let mut name = program.file_stem().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(tag);
    if let Some(extension) = program.extension() {
        name.push(".");
        name.push(extension);
    }
    program.with_file_name(name)
}

/// Lo que se deja al lado: el programa nuevo antes de ocupar su sitio y el
/// de antes, hasta que se ve que el nuevo arranca.
const FRESH: &str = "nuevo";
const ASIDE: &str = "anterior";

/// Saca el programa del paquete, comprueba que funciona aquí y lo pone en el
/// sitio del que hay. Devuelve dónde ha quedado el de antes.
fn replace_program(job: &Job) -> Result<PathBuf, Failure> {
    let mut data = Vec::new();
    open_verified(job.file, job.package)?
        .read_to_end(&mut data)
        .map_err(|e| Failure::new(Trouble::Damaged, e.to_string()))?;
    let bytes = match job.origin.wanted().kind {
        Kind::Zip => archive::from_zip(&data, &format!("{PROGRAM}.exe")),
        _ => archive::from_tar_gz(&data, PROGRAM),
    }
    .map_err(|e| Failure::new(Trouble::Package, e))?;
    drop(data);

    let fresh = beside(job.program, FRESH);
    let aside = beside(job.program, ASIDE);
    let result = write_program(&fresh, &bytes, job.program)
        .and_then(|()| check_program(&fresh, job.version))
        .and_then(|()| {
            swap(job.program, &fresh, &aside).map_err(|e| Failure::io(Trouble::Folder, &e))
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&fresh);
    }
    result.map(|()| aside)
}

/// Escribe el programa nuevo, con los permisos del que hay.
fn write_program(fresh: &Path, bytes: &[u8], current: &Path) -> Result<(), Failure> {
    let write = || -> std::io::Result<()> {
        // (De un intento que se quedó a medias.)
        if fresh.exists() {
            std::fs::remove_file(fresh)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(fresh)?;
        file.write_all(bytes)?;
        file.set_permissions(std::fs::metadata(current)?.permissions())?;
        file.sync_all()
    };
    write().map_err(|e| Failure::io(Trouble::Folder, &e))
}

/// Pregunta su versión al programa nuevo: tiene que poder ejecutarse aquí y
/// ser la versión y la edición que se esperan.
fn check_program(program: &Path, version: &str) -> Result<(), Failure> {
    let mut command = Command::new(program);
    command.arg("--version");
    let answer = output(command, ANSWER).map_err(|e| Failure::new(Trouble::Program, e))?;
    if answers(&answer, version) {
        Ok(())
    } else {
        Err(Failure::new(Trouble::Program, answer))
    }
}

/// ¿Es eso lo que contesta a `--version` la versión que se espera, de esta
/// edición? (Véase `crate::launch::version`: el texto de la edición depende
/// del idioma.)
fn answers(answer: &str, version: &str) -> bool {
    let Some(rest) = answer
        .trim_start()
        .strip_prefix("GodRemote ")
        .and_then(|rest| rest.strip_prefix(version))
    else {
        return false;
    };
    // (La reforzada lo dice; la completa, no.)
    let hardened = ["reforzada", "ardened"]
        .iter()
        .any(|word| rest.contains(word));
    rest.starts_with(|c: char| c.is_whitespace()) && hardened != crate::HAS_EMBEDDED_RDP
}

/// Pone `fresh` en el sitio de `program` y aparta el que había en `aside`.
#[cfg(not(windows))]
fn swap(program: &Path, fresh: &Path, aside: &Path) -> std::io::Result<()> {
    if aside.exists() {
        std::fs::remove_file(aside)?;
    }
    // El de ahora se queda además con el otro nombre, y el nuevo ocupa su
    // sitio de una vez: en ningún momento falta el programa. (Donde no hay
    // enlaces, una copia.)
    if std::fs::hard_link(program, aside).is_err() {
        std::fs::copy(program, aside)?;
    }
    std::fs::rename(fresh, program).inspect_err(|_| {
        let _ = std::fs::remove_file(aside);
    })
}

/// Windows no deja escribir encima de un programa abierto, pero sí cambiarle
/// el nombre.
#[cfg(windows)]
fn swap(program: &Path, fresh: &Path, aside: &Path) -> std::io::Result<()> {
    if aside.exists() {
        std::fs::remove_file(aside)?;
    }
    rename(program, aside)?;
    rename(fresh, program).inspect_err(|_| {
        let _ = rename(aside, program);
    })
}

/// Un `rename` que insiste un poco: un antivirus puede tener el fichero
/// abierto un momento.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(e) if cfg!(windows) && tries < 20 && e.kind() != std::io::ErrorKind::NotFound => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(250));
            }
            result => return result,
        }
    }
}

/// Deshace el cambio: el de antes, que está en `aside`, vuelve a su sitio.
pub fn go_back(program: &Path, aside: &Path) -> std::io::Result<()> {
    let bundle = bundle_of(program);
    let (current, failed) = match &bundle {
        // La aplicación de macOS se cambió entera.
        Some(bundle) => (bundle.as_path(), hidden_beside(bundle, FRESH)),
        None if cfg!(windows) => (program, beside(program, FRESH)),
        // Un ejecutable suelto ocupa el sitio de otro de una vez.
        None => return std::fs::rename(aside, program),
    };
    // Lo demás no se puede poner encima: antes se aparta el que falla.
    let discard = || {
        let _ = match bundle {
            Some(_) => std::fs::remove_dir_all(&failed),
            None => std::fs::remove_file(&failed),
        };
    };
    discard();
    // (Puede no haber nada que apartar: un antivirus se ha llevado el nuevo.
    // Y si es que no se deja, lo dirá lo de abajo.)
    let _ = rename(current, &failed);
    rename(aside, current).inspect_err(|_| {
        let _ = rename(&failed, current);
    })?;
    discard();
    Ok(())
}

/// Borra lo que haya quedado al lado del programa: el de antes, una vez que
/// el nuevo ha arrancado, o lo de un intento a medias.
pub fn tidy(program: &Path) {
    // (En Windows no se deja borrar uno que siga abierto en otra ventana: ya
    // se hará la próxima vez.)
    if let Some(bundle) = bundle_of(program) {
        let _ = std::fs::remove_dir_all(hidden_beside(&bundle, ASIDE));
        let _ = std::fs::remove_dir_all(hidden_beside(&bundle, FRESH));
    } else {
        let _ = std::fs::remove_file(beside(program, ASIDE));
        let _ = std::fs::remove_file(beside(program, FRESH));
    }
}

// --- La aplicación de macOS ----------------------------------------------------------

/// Las herramientas del sistema (en las pruebas, otras).
struct Tools {
    hdiutil: PathBuf,
    ditto: PathBuf,
    codesign: PathBuf,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            hdiutil: "/usr/bin/hdiutil".into(),
            ditto: "/usr/bin/ditto".into(),
            codesign: "/usr/bin/codesign".into(),
        }
    }
}

/// `.GodRemote.nuevo.app`, al lado de `GodRemote.app` y sin que se vea.
fn hidden_beside(bundle: &Path, tag: &str) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(beside(bundle, tag).file_name().unwrap_or_default());
    bundle.with_file_name(name)
}

/// Cambia la aplicación entera por la que viene en la imagen de disco.
/// Devuelve dónde ha quedado la de antes.
fn replace_bundle(job: &Job, bundle: &Path, tools: &Tools) -> Result<PathBuf, Failure> {
    drop(open_verified(job.file, job.package)?);
    let fresh = hidden_beside(bundle, FRESH);
    let aside = hidden_beside(bundle, ASIDE);
    let folder = |e: std::io::Error| Failure::io(Trouble::Folder, &e);
    if fresh.exists() {
        std::fs::remove_dir_all(&fresh).map_err(folder)?;
    }
    let result = copy_from_image(job.file, &fresh, tools)
        .and_then(|()| {
            let mut verify = Command::new(&tools.codesign);
            verify.args(["--verify", "--deep", "--strict"]).arg(&fresh);
            output(verify, TOOL).map_err(|e| Failure::new(Trouble::Package, e))
        })
        .and_then(|_| check_program(&fresh.join("Contents/MacOS").join(PROGRAM), job.version))
        .and_then(|()| {
            if aside.exists() {
                std::fs::remove_dir_all(&aside).map_err(folder)?;
            }
            std::fs::rename(bundle, &aside).map_err(folder)?;
            std::fs::rename(&fresh, bundle).map_err(|e| {
                let _ = std::fs::rename(&aside, bundle);
                folder(e)
            })
        });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&fresh);
    }
    result.map(|()| aside)
}

/// Monta la imagen sin que se vea en el Finder, copia la aplicación a
/// `target` y la desmonta.
fn copy_from_image(image: &Path, target: &Path, tools: &Tools) -> Result<(), Failure> {
    let mount = image.with_extension("montada");
    std::fs::create_dir_all(&mount).map_err(|e| Failure::io(Trouble::Disk, &e))?;
    // (Sin enlaces por el camino: para desmontarla, `hdiutil` quiere la ruta
    // con la que consta como montada.)
    let mount = mount.canonicalize().unwrap_or(mount);
    let mut attach = Command::new(&tools.hdiutil);
    attach
        .args(["attach", "-nobrowse", "-readonly", "-noautoopen"])
        .arg("-mountpoint")
        .arg(&mount)
        .arg(image);
    let attached = output(attach, TOOL).map_err(|e| Failure::new(Trouble::Package, e));
    let result = attached.and_then(|_| {
        let app = only_app(&mount)
            .ok_or_else(|| Failure::new(Trouble::Package, "dmg: no está la aplicación"))?;
        let mut copy = Command::new(&tools.ditto);
        copy.arg(app).arg(target);
        // (Falla casi siempre por no poder escribir ahí.)
        output(copy, TOOL).map_err(|e| Failure::new(Trouble::Folder, e))
    });
    // Justo después de copiar, el sistema puede tenerla aún ocupada.
    for force in [false, false, true] {
        let mut detach = Command::new(&tools.hdiutil);
        detach.arg("detach").arg(&mount);
        if force {
            detach.arg("-force");
        }
        if output(detach, TOOL).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let _ = std::fs::remove_dir(&mount);
    result.map(|_| ())
}

/// La única aplicación de una carpeta.
fn only_app(folder: &Path) -> Option<PathBuf> {
    let mut apps = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        // (Sin seguir enlaces: el de «Aplicaciones» no cuenta.)
        .filter(|path| path.symlink_metadata().is_ok_and(|m| m.is_dir()))
        .filter(|path| path.extension().is_some_and(|e| e == "app"));
    let app = apps.next()?;
    apps.next().is_none().then_some(app)
}

// --- Volver a abrir --------------------------------------------------------------------

/// Vuelve a abrir GodRemote. Devuelve el proceso, para vigilarlo
/// ([`stays_open`]).
pub fn open_again(origin: Option<&Origin>, program: &Path) -> std::io::Result<Child> {
    let mut command = match origin {
        // La aplicación de macOS se abre por el sistema, que es como lo hace
        // el Finder. (Con otra carpeta de datos no: `open` no la pasaría.) Lo
        // que se vigila entonces es `open`, que acaba enseguida: con un error
        // si el sistema no la ha podido abrir.
        Some(Origin::Bundle(bundle)) if std::env::var_os("GODREMOTE_HOME").is_none() => {
            let mut command = Command::new("/usr/bin/open");
            command.arg("-n").arg(bundle);
            command
        }
        _ => Command::new(program),
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Los motores de dibujo que ya han fallado los prueba el nuevo otra vez:
    // solo si este proceso es uno relanzado trae la lista puesta.
    if std::env::var_os(crate::render::ERRORS_ENV).is_some() {
        command
            .env_remove(crate::render::ERRORS_ENV)
            .env_remove(crate::render::ENV);
    }
    // En su propio grupo: si este se abrió desde un terminal, al cerrarlo no
    // se lleva por delante al nuevo.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    retry_busy(|| command.spawn())
}

/// Vigila el programa recién abierto. Si se cierra enseguida con un error,
/// dice cuál.
pub fn stays_open(child: &mut Child) -> Result<(), String> {
    match wait(child, WATCH) {
        Ok(Some(status)) if !status.success() => Err(status.to_string()),
        _ => Ok(()),
    }
}

// --- Procesos ----------------------------------------------------------------------------

/// Espera a que acabe, como mucho `limit`.
fn wait(child: &mut Child, limit: Duration) -> std::io::Result<Option<ExitStatus>> {
    let end = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= end {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Repite lo de abrir un programa recién escrito mientras el sistema diga
/// que aún lo está escribiendo alguien (otro hilo que esté lanzando un
/// proceso tiene, por un instante, los mismos ficheros abiertos).
fn retry_busy<T>(mut open: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..40 {
        match open() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
    open()
}

/// Ejecuta algo y da lo que escribe. Un error es que no se ha podido, que ha
/// tardado más de `limit` (entonces se para) o que ha acabado mal; en ese
/// caso, con lo que haya dicho.
fn output(mut command: Command, limit: Duration) -> Result<String, String> {
    /// Lo más que se guarda de lo que escriba.
    const MAX: u64 = 16 * 1024;
    let mut child = retry_busy(|| {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    })
    .map_err(|e| e.to_string())?;
    let (send, receive) = std::sync::mpsc::channel();
    let read = |which: usize, stream: Option<Box<dyn Read + Send>>| {
        let Some(mut stream) = stream else { return };
        let send = send.clone();
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stream.by_ref().take(MAX).read_to_end(&mut text);
            let _ = send.send((which, String::from_utf8_lossy(&text).into_owned()));
            // (Lo que sobre se lee igual, para que no se quede atascado.)
            let _ = std::io::copy(&mut stream, &mut std::io::sink());
        });
    };
    read(0, child.stdout.take().map(|s| Box::new(s) as _));
    read(1, child.stderr.take().map(|s| Box::new(s) as _));
    drop(send);
    let status = wait(&mut child, limit).map_err(|e| e.to_string())?;
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    // (Con el proceso acabado, lo que escribió ya está: el plazo es por si
    // ha dejado otro detrás con la salida abierta.)
    let mut texts = [String::new(), String::new()];
    while let Ok((which, text)) = receive.recv_timeout(Duration::from_secs(2)) {
        texts[which] = text;
    }
    let [out, err] = texts;
    match status {
        Some(status) if status.success() => Ok(out),
        Some(status) => Err(format!("{status} {} {}", err.trim(), out.trim())),
        None => Err(format!("> {} s", limit.as_secs())),
    }
}

#[cfg(test)]
mod tests;
