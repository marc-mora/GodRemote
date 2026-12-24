//! La actualización, con programas de verdad: lo que solo se ve en cada
//! sistema, y el recorrido entero con la aplicación abierta.
//!
//! - En todos, cambiar un ejecutable que está en marcha por el de un paquete
//!   (el `.zip` en Windows y el `.tar.gz` en los demás), volver a abrirlo y
//!   dar marcha atrás si el nuevo no arranca; y con qué parámetros se llama
//!   al instalador.
//! - En Windows, además, que se espera a la última ventana.
//! - En macOS, cambiar la aplicación por la de una imagen de disco.
//! - En Linux, GodRemote contra un «GitHub» local: encuentra la versión
//!   nueva, la baja, la comprueba y la instala al cerrarse.
//!
//! Las «versiones» son el programa de `tests/updater/program.rs`, compilado
//! con `rustc`. Lo que falte en el equipo omite su prueba y lo dice.
#![cfg(feature = "aviso-versiones")]

#[cfg(all(target_os = "linux", debug_assertions))]
mod common;
#[cfg(all(target_os = "linux", debug_assertions))]
#[path = "common/tls.rs"]
mod tls;

use std::collections::BTreeMap;
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use godremote::updater::exit::{self, End, Order, Place};
use godremote::updater::install;
use godremote::updater::manifest::{EDITION, Keys, MANIFEST, SIGNATURE};
use godremote::updater::origin::{self, Origin, PROGRAM, Support};
use godremote::updater::store::{Ready, Store};
use godremote::updater::trouble::Trouble;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::{HashAlg, LineEnding, PrivateKey};

/// La versión que hay y la nueva.
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const NEW: &str = "99.0.0";
/// Lo que se espera por algo que hace otro proceso.
const PATIENCE: Duration = Duration::from_secs(60);

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !ready() {
        assert!(Instant::now() < deadline, "no llegó: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

// --- Los programas y los paquetes ----------------------------------------------

type Built = Option<Arc<Vec<u8>>>;

/// El programa de mentira, con esa versión y acabando con ese código. `None`
/// si no hay `rustc`.
fn program(version: &'static str, code: i32) -> Built {
    static BUILT: Mutex<BTreeMap<(&str, i32), Built>> = Mutex::new(BTreeMap::new());
    BUILT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry((version, code))
        .or_insert_with(|| build(version, code).map(Arc::new))
        .clone()
}

fn build(version: &str, code: i32) -> Option<Vec<u8>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("programa.exe");
    // El de la ruta o, si no está en ella, el que acompaña a cargo.
    let beside = option_env!("CARGO").map(|cargo| Path::new(cargo).with_file_name("rustc"));
    let output = std::iter::once(PathBuf::from("rustc"))
        .chain(beside)
        .find_map(|rustc| {
            Command::new(rustc)
                .current_dir(root)
                .args(["--edition", "2021", "-o"])
                .arg(&out)
                .arg(root.join("tests/updater/program.rs"))
                .env("PRUEBA_VERSION", version)
                .env("PRUEBA_CODIGO", code.to_string())
                .output()
                .ok()
        })?;
    assert!(
        output.status.success(),
        "rustc no ha podido compilar el programa de mentira: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(std::fs::read(&out).unwrap())
}

/// Lo deja en su sitio y ejecutable.
fn place_program(path: &Path, data: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // (En Windows, el que hubiera puede seguir cogido un momento: por el
    // proceso que acaba de terminar o por un antivirus.)
    let deadline = Instant::now() + PATIENCE;
    while let Err(error) = std::fs::write(path, data) {
        assert!(Instant::now() < deadline, "{}: {error}", path.display());
        std::thread::sleep(Duration::from_millis(100));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Abre un programa recién escrito. (Mientras otra prueba lanza el suyo, el
/// sistema puede creer por un instante que este aún lo está escribiendo
/// alguien.)
fn spawn(command: &mut Command) -> Child {
    let mut tries = 0;
    loop {
        match command.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 100 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            result => return result.unwrap_or_else(|e| panic!("{command:?}: {e}")),
        }
    }
}

/// Lo que contesta a `--version`.
fn version_of(program: &Path) -> String {
    let mut command = Command::new(program);
    command.arg("--version").stdout(Stdio::piped());
    let output = spawn(&mut command).wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.split_whitespace().nth(1).unwrap_or(&text).to_string()
}

fn sha256(data: &[u8]) -> String {
    use sha2::Digest as _;
    let hash = sha2::Sha256::digest(data);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Un `.tar.gz` como los que se publican, con el programa y el manual.
fn tar_gz(program: &[u8]) -> Vec<u8> {
    let entry = |name: &str, body: &[u8]| {
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..108].copy_from_slice(b"0000755\0");
        header[124..136].copy_from_slice(format!("{:011o}\0", body.len()).as_bytes());
        header[148..156].copy_from_slice(b"        ");
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        let mut entry = [&header, body].concat();
        entry.resize(entry.len().next_multiple_of(512), 0);
        entry
    };
    let tar = [
        entry("./LEEME.md", b"el manual"),
        entry(&format!("./{PROGRAM}"), program),
        vec![0; 1024],
    ];
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&tar.concat()).unwrap();
    gz.finish().unwrap()
}

/// Lo mismo, en un `.zip`.
fn zip(program: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    let name = format!("{PROGRAM}.exe");
    let files = [("LEEME.md", b"el manual".as_slice()), (&name, program)];
    for (name, body) in files {
        let mut deflate =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        deflate.write_all(body).unwrap();
        let packed = deflate.finish().unwrap();
        let mut crc = flate2::Crc::new();
        crc.update(body);
        let offset = out.len() as u32;
        // Lo que se repite en las dos cabeceras: versión, opciones, método
        // (8, «deflate»), hora, suma y tamaños.
        let mut common = Vec::new();
        for field in [20u16, 0, 8, 0, 0] {
            common.extend_from_slice(&field.to_le_bytes());
        }
        for field in [crc.sum(), packed.len() as u32, body.len() as u32] {
            common.extend_from_slice(&field.to_le_bytes());
        }
        common.extend_from_slice(&(name.len() as u16).to_le_bytes());
        common.extend_from_slice(&[0, 0]);
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&common);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
        directory.extend_from_slice(b"PK\x01\x02\x14\0");
        directory.extend_from_slice(&common);
        directory.extend_from_slice(&[0; 10]);
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
    }
    let (size, offset) = (directory.len() as u32, out.len() as u32);
    out.extend_from_slice(&directory);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0\x02\0\x02\0");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

/// La clave con la que se firma aquí.
fn key() -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]))
}

/// La pública, como en `empaquetado/claves-actualizacion.pub`.
fn public_key() -> String {
    key().public_key().to_openssh().unwrap()
}

/// El fichero que describe la versión nueva, con ese paquete, y su firma.
fn describe(system: &str, kind: &str, file: &str, data: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let manifest = serde_json::to_vec(&serde_json::json!({
        "formato": 1, "version": NEW, "paquetes": [{
            "edicion": EDITION, "sistema": system, "tipo": kind,
            "fichero": file, "tamano": data.len(), "sha256": sha256(data),
        }],
    }))
    .unwrap();
    let signature = key()
        .sign("godremote-actualizacion", HashAlg::Sha512, &manifest)
        .unwrap()
        .to_pem(LineEnding::LF)
        .unwrap();
    (manifest, signature.into_bytes())
}

// --- Una copia de GodRemote ------------------------------------------------------

/// Una copia de la versión de ahora, con su carpeta de datos.
struct Bench {
    dir: tempfile::TempDir,
    program: PathBuf,
    store: Store,
    support: Support,
}

impl Bench {
    /// El programa suelto, en una carpeta con espacios y acentos. `None` si
    /// aquí no se puede probar.
    fn loose() -> Option<Self> {
        let name = format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX);
        let bench = Self::at(&Path::new("Mi escritorio de Ñuñoa").join(name))?;
        if !matches!(&bench.support, Support::Full(Origin::Portable(_))) {
            eprintln!(
                "OMITIDA: aquí no se publican paquetes ({:?})",
                bench.support
            );
            return None;
        }
        Some(bench)
    }

    fn at(program_at: &Path) -> Option<Self> {
        let Some(old) = program(CURRENT, 0) else {
            eprintln!("OMITIDA: hace falta rustc para los programas de mentira");
            return None;
        };
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join(program_at);
        place_program(&program, &old);
        std::fs::write(dir.path().join("abiertos.txt"), "").unwrap();
        let store = Store::new(
            dir.path().join("datos").join("actualizaciones"),
            program.clone(),
        );
        let support = origin::detect(Some(&program), true);
        Some(Self {
            dir,
            program,
            store,
            support,
        })
    }

    /// Deja un paquete bajado y listo, del tipo que toca. Devuelve su ruta.
    fn has_ready(&self, file: &str, data: &[u8]) -> PathBuf {
        let wanted = self.support.origin().unwrap().wanted();
        let kind = match wanted.kind {
            godremote::updater::manifest::Kind::Installer => "instalador",
            godremote::updater::manifest::Kind::Zip => "zip",
            godremote::updater::manifest::Kind::TarGz => "tar.gz",
            godremote::updater::manifest::Kind::Deb => "deb",
            godremote::updater::manifest::Kind::Dmg => "dmg",
        };
        let (manifest, signature) = describe(wanted.system, kind, file, data);
        let folder = self.store.folder(NEW);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(file);
        place_program(&path, data);
        std::fs::write(folder.join(MANIFEST), manifest).unwrap();
        std::fs::write(folder.join(SIGNATURE), signature).unwrap();
        self.store
            .update(|record| {
                record.attempt = None;
                record.ready = Some(Ready {
                    version: NEW.into(),
                    file: file.into(),
                    requested: false,
                });
            })
            .unwrap();
        path
    }

    /// Lo mismo, con este programa dentro.
    fn has_program_ready(&self, program: &[u8]) -> PathBuf {
        if cfg!(windows) {
            self.has_ready("GodRemote-windows-x64.zip", &zip(program))
        } else {
            self.has_ready("GodRemote-linux-x64.tar.gz", &tar_gz(program))
        }
    }

    /// Lo que se hace al cerrar la ventana y después de cerrarla.
    fn close(&self, reopen: bool, blocked: &dyn Fn(&Origin) -> bool) -> End {
        let order = Order {
            install: true,
            reopen: reopen.then(|| serde_json::json!(["las pestañas"])),
        };
        exit::leave(&self.store, order);
        Place {
            store: &self.store,
            support: &self.support,
            keys: &Keys::parse(&public_key()),
            running: CURRENT,
            blocked,
        }
        .finish(std::process::id())
    }

    /// Qué versiones se han abierto, en orden.
    fn opened(&self) -> Vec<String> {
        let notes = std::fs::read_to_string(self.dir.path().join("abiertos.txt")).unwrap();
        notes.lines().map(str::to_string).collect()
    }

    /// Espera a que se hayan abierto esas.
    fn waits_for(&self, expected: &[&str]) {
        let deadline = Instant::now() + PATIENCE;
        while self.opened() != expected {
            assert!(
                Instant::now() < deadline,
                "se esperaba {expected:?} y se ha abierto {:?}; {}",
                self.opened(),
                self.state()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Cómo está todo, para contar un fallo.
    fn state(&self) -> String {
        let folder = self.program.parent().unwrap();
        format!("{:?}; {:?}", names(folder), self.store.record())
    }
}

/// Lo que hay en una carpeta, por orden.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap_or_else(|e| panic!("{}: {e}", folder.display()))
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Un programa de mentira abierto. Al soltarlo se cierra y se espera a que
/// acabe.
struct Open(Child);

impl Open {
    /// `mutex`: el que mantiene mientras está abierto (en Windows).
    fn start(program: &Path, mutex: Option<String>) -> Self {
        let mut child = spawn(
            Command::new(program)
                .arg("--abierto")
                .args(mutex)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped()),
        );
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line.trim(), "abierto");
        Self(child)
    }

    fn is_running(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

/// Nadie lo impide.
fn free(_: &Origin) -> bool {
    false
}

// --- En todos los sistemas -----------------------------------------------------------

#[test]
fn the_program_is_changed_while_it_is_open() {
    let Some(bench) = Bench::loose() else { return };
    // Como en la aplicación: el que se cambia está en marcha.
    let mut open = Open::start(&bench.program, None);
    bench.has_program_ready(&program(NEW, 0).unwrap());
    assert_eq!(
        bench.close(false, &free),
        End::Installed,
        "{}",
        bench.state()
    );

    assert_eq!(version_of(&bench.program), NEW);
    assert!(open.is_running(), "la ventana abierta sigue con el suyo");
    assert_eq!(bench.opened(), [""; 0], "no se vuelve a abrir sola");
    let record = bench.store.record();
    assert_eq!(record.installed, NEW);
    assert_eq!((record.ready, record.exit), (None, None));
    // El de antes sigue ahí, con otro nombre, y funciona.
    let folder = bench.program.parent().unwrap();
    let aside = format!("{PROGRAM}.anterior{}", std::env::consts::EXE_SUFFIX);
    assert_eq!(version_of(&folder.join(&aside)), CURRENT);

    // El nuevo se abre, y cuando ya no queda ninguna ventana de las de antes
    // se recoge lo que sobra. (Un antivirus puede tenerlo cogido un momento.)
    drop(open);
    let status = spawn(&mut Command::new(&bench.program)).wait().unwrap();
    assert!(status.success(), "{status}");
    assert_eq!(bench.opened(), [NEW]);
    let name = bench.program.file_name().unwrap().to_str().unwrap();
    wait_for("que solo quede el programa nuevo", || {
        install::tidy(&bench.program);
        names(folder) == [name]
    });
}

#[test]
fn it_opens_again_after_the_change() {
    let Some(bench) = Bench::loose() else { return };
    bench.has_program_ready(&program(NEW, 0).unwrap());
    assert_eq!(
        bench.close(true, &free),
        End::Installed,
        "{}",
        bench.state()
    );
    bench.waits_for(&[NEW]);
    // Las pestañas esperan a la que se ha abierto.
    let back = bench.store.record().back.expect("las pestañas");
    assert_eq!(back.tabs, serde_json::json!(["las pestañas"]));
}

#[test]
fn if_the_new_version_does_not_open_the_old_one_is_back() {
    let Some(bench) = Bench::loose() else { return };
    bench.has_program_ready(&program(NEW, 3).unwrap());
    bench.close(true, &free);
    bench.waits_for(&[NEW, CURRENT]);
    assert_eq!(version_of(&bench.program), CURRENT, "{}", bench.state());
    let record = bench.store.record();
    assert_eq!(record.installed, "");
    let failure = record.attempt.unwrap().failure().unwrap();
    assert_eq!(failure.trouble, Trouble::Crashed);
    assert!(failure.detail.contains('3'), "{failure}");
}

#[test]
fn nothing_changes_if_the_package_is_not_right() {
    let Some(bench) = Bench::loose() else { return };
    let failed = |trouble: Trouble| {
        assert_eq!(bench.close(false, &free), End::Failed, "{}", bench.state());
        let failure = bench.store.record().attempt.unwrap().failure().unwrap();
        assert_eq!(failure.trouble, trouble, "{failure}");
        assert_eq!(version_of(&bench.program), CURRENT);
    };
    // Cambiado después de bajarlo.
    let package = bench.has_program_ready(&program(NEW, 0).unwrap());
    let mut data = std::fs::read(&package).unwrap();
    let middle = data.len() / 2;
    data[middle] ^= 1;
    place_program(&package, &data);
    failed(Trouble::Damaged);
    // Bien firmado, pero lo que lleva dentro no es esa versión, o no se puede
    // ejecutar.
    bench.has_program_ready(&program(CURRENT, 0).unwrap());
    failed(Trouble::Program);
    bench.has_program_ready(b"esto no es un programa");
    failed(Trouble::Program);
    assert_eq!(bench.opened(), [""; 0]);
}

/// Un instalador de mentira, que apunta sus argumentos.
#[test]
fn the_installer_gets_its_parameters() {
    let name = format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX);
    let Some(mut bench) = Bench::at(&Path::new("Programas de Ñuñoa").join(name)) else {
        return;
    };
    bench.support = Support::Full(Origin::Installer);
    let installer = program(NEW, 0).unwrap();
    let log = bench.store.log();
    let language = match godremote::i18n::current() {
        godremote::i18n::Lang::Es => "/LANG=es",
        godremote::i18n::Lang::En => "/LANG=en",
    };
    for reopen in [false, true] {
        let _ = std::fs::remove_file(&log);
        bench.has_ready("GodRemote-windows-x64-instalador.exe", &installer);
        assert_eq!(
            bench.close(reopen, &free),
            End::HandedOver,
            "{}",
            bench.state()
        );
        wait_for("los argumentos del instalador", || log.exists());
        let text = std::fs::read_to_string(&log).unwrap();
        let mut expected = vec!["/SILENT", "/NORESTART", "/NOCLOSEAPPLICATIONS", language];
        if reopen {
            expected.push("/REABRIR=1");
        }
        let log = format!("/LOG={}", log.display());
        expected.push(&log);
        assert_eq!(text.lines().collect::<Vec<_>>(), expected);
        // Aquí no se toca nada, ni se abre: lo hace él.
        assert_eq!(version_of(&bench.program), CURRENT);
        let attempt = bench.store.record().attempt.unwrap();
        assert!(attempt.installer && attempt.version == NEW, "{attempt:?}");
    }
    assert_eq!(bench.opened(), [""; 0]);
}

// --- En Windows ------------------------------------------------------------------------

/// El instalador no puede cambiar un programa abierto: se encarga la última
/// ventana que se cierre.
#[test]
fn on_windows_the_last_window_installs() {
    if !cfg!(windows) {
        return;
    }
    let Some(mut bench) = Bench::loose() else {
        return;
    };
    if godremote::running::others() {
        eprintln!("OMITIDA: hay un GodRemote abierto en este equipo");
        return;
    }
    bench.support = Support::Full(Origin::Installer);
    bench.has_ready(
        "GodRemote-windows-x64-instalador.exe",
        &program(NEW, 0).unwrap(),
    );
    // (Es la única prueba que toca ese mutex: las demás van a la vez.)
    let other = Open::start(&bench.program, Some(godremote::running::name()));
    let ours = godremote::running::announce();
    assert!(godremote::running::others(), "la otra ventana se nota");
    drop(ours);
    let end = bench.close(false, &exit::blocked);
    assert_eq!(end, End::Postponed, "{}", bench.state());
    assert!(bench.store.record().ready.is_some(), "{}", bench.state());
    assert!(
        !bench.store.log().exists(),
        "no se ha llamado al instalador"
    );

    drop(other);
    let ours = godremote::running::announce();
    assert!(!godremote::running::others(), "la nuestra no cuenta");
    drop(ours);
    let end = bench.close(false, &exit::blocked);
    assert_eq!(end, End::HandedOver, "{}", bench.state());
    wait_for("los argumentos del instalador", || {
        bench.store.log().exists()
    });
}

// --- En macOS --------------------------------------------------------------------------

/// Ejecuta una herramienta de macOS y dice si ha ido bien.
fn mac_tool(program: &str, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{program} {args:?}: {} {} {}",
        output.status,
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

/// Una aplicación como la que hace `empaquetado/empaquetar.sh`, firmada «ad
/// hoc» y con ese programa dentro.
fn make_app(app: &Path, version: &str, program: &[u8]) {
    place_program(&app.join("Contents/MacOS").join(PROGRAM), program);
    std::fs::write(
        app.join("Contents/Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>{PROGRAM}</string>
  <key>CFBundleIdentifier</key><string>prueba.godremote.actualizador</string>
  <key>CFBundleName</key><string>GodRemote</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>LSUIElement</key><true/>
</dict>
</plist>
"#
        ),
    )
    .unwrap();
    mac_tool(
        "/usr/bin/codesign",
        &[
            "--force".as_ref(),
            "--deep".as_ref(),
            "--sign".as_ref(),
            "-".as_ref(),
            app.as_ref(),
        ],
    )
    .unwrap();
}

/// La imagen de disco con esa aplicación, como la que se publica.
fn make_image(folder: &Path, image: &Path) {
    // (`hdiutil` falla a veces con «recurso ocupado» en máquinas recién
    // arrancadas: se insiste, como al empaquetar.)
    let mut tries = 0;
    while let Err(error) = mac_tool(
        "/usr/bin/hdiutil",
        &[
            "create".as_ref(),
            "-volname".as_ref(),
            "GodRemote".as_ref(),
            "-srcfolder".as_ref(),
            folder.as_ref(),
            "-size".as_ref(),
            "60m".as_ref(),
            "-ov".as_ref(),
            "-format".as_ref(),
            "UDZO".as_ref(),
            image.as_ref(),
        ],
    ) {
        tries += 1;
        assert!(tries < 8, "no se ha podido hacer la imagen: {error}");
        eprintln!("se reintenta la imagen: {error}");
        std::thread::sleep(Duration::from_secs(5 * tries));
    }
}

#[test]
fn on_macos_the_application_comes_from_a_disk_image() {
    if !cfg!(target_os = "macos") {
        return;
    }
    let folder = Path::new("Mis aplicaciones de Ñuñoa");
    let app = folder.join("GodRemote.app");
    let program_at = app.join("Contents/MacOS").join(PROGRAM);
    let Some(bench) = Bench::at(&program_at) else {
        return;
    };
    let (folder, app) = (bench.dir.path().join(folder), bench.dir.path().join(app));
    assert!(
        matches!(&bench.support, Support::Full(Origin::Bundle(found)) if *found == app),
        "{:?}",
        bench.support
    );
    make_app(&app, CURRENT, &program(CURRENT, 0).unwrap());

    // ¿Se pueden abrir aplicaciones aquí? (Sin una sesión gráfica, no.) Se
    // prueba con la de ahora, para no culpar al cambio.
    let opens = mac_tool("/usr/bin/open", &["-n".as_ref(), app.as_ref()])
        .map_err(|error| eprintln!("open: {error}"))
        .is_ok();
    let deadline = Instant::now() + Duration::from_secs(20);
    while opens && bench.opened().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    let opens = !bench.opened().is_empty();
    if !opens {
        eprintln!("aquí no se pueden abrir aplicaciones: se cambia sin volver a abrirla");
    }
    // ¿Y cambiarlas de sitio? macOS puede reservárselo.
    let moved = folder.join("Otra.app");
    if let Err(error) = std::fs::rename(&app, &moved).and_then(|()| std::fs::rename(&moved, &app)) {
        eprintln!("OMITIDA: macOS no deja a este proceso cambiar aplicaciones ({error})");
        return;
    }

    let contents = bench.dir.path().join("imagen");
    make_app(
        &contents.join("GodRemote.app"),
        NEW,
        &program(NEW, 0).unwrap(),
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", contents.join("Aplicaciones")).unwrap();
    let image = bench.dir.path().join("nueva.dmg");
    make_image(&contents, &image);
    bench.has_ready(
        "GodRemote-macos-universal.dmg",
        &std::fs::read(&image).unwrap(),
    );

    assert_eq!(
        bench.close(opens, &free),
        End::Installed,
        "{}",
        bench.state()
    );
    assert_eq!(version_of(&bench.program), NEW);
    mac_tool(
        "/usr/bin/codesign",
        &[
            "--verify".as_ref(),
            "--deep".as_ref(),
            "--strict".as_ref(),
            app.as_ref(),
        ],
    )
    .unwrap();
    if opens {
        bench.waits_for(&[CURRENT, NEW]);
    }
    // La de antes sigue al lado, sin que se vea, hasta que se recoge; y la
    // imagen no se ha quedado montada.
    let aside = folder.join(".GodRemote.anterior.app");
    assert_eq!(
        version_of(&aside.join("Contents/MacOS").join(PROGRAM)),
        CURRENT
    );
    let left = names(&bench.store.folder(NEW));
    assert!(
        !left.iter().any(|name| name.ends_with("montada")),
        "{left:?}"
    );
    install::tidy(&bench.program);
    assert_eq!(names(&folder), ["GodRemote.app"]);
}

// --- En Linux, la aplicación entera -------------------------------------------------------

/// Un GodRemote de verdad abierto en su propia pantalla: se entera de que
/// hay una versión nueva, la baja de un «GitHub» local y la comprueba; al
/// cerrar la ventana la instala, y no se vuelve a abrir solo.
///
/// (De dónde se baja y con qué clave se comprueba solo se puede cambiar en
/// las compilaciones de depuración.)
#[cfg(all(target_os = "linux", debug_assertions))]
#[test]
fn the_application_updates_itself_when_it_is_closed() {
    if let Some(missing) = ["Xvfb", "xdotool", "openssl"]
        .into_iter()
        .find(|name| common::find_program(name).is_none())
    {
        eprintln!("OMITIDA: falta {missing}");
        return;
    }
    let Some(bench) = Bench::loose() else { return };
    // La aplicación, fuera de la carpeta de cargo y con su nombre.
    std::fs::remove_file(&bench.program).unwrap();
    let built = env!("CARGO_BIN_EXE_godremote");
    if std::fs::hard_link(built, &bench.program).is_err() {
        std::fs::copy(built, &bench.program).unwrap();
    }

    // El «GitHub», y lo que se le pide.
    let file = "GodRemote-linux-x64.tar.gz";
    let package = tar_gz(&program(NEW, 0).unwrap());
    let (manifest, signature) = describe("linux-x64", "tar.gz", file, &package);
    let certificates = bench.dir.path().join("certificados");
    std::fs::create_dir(&certificates).unwrap();
    assert!(
        tls::authority(&certificates, "prueba") && tls::server_certificate(&certificates, "prueba"),
        "openssl no ha podido hacer los certificados"
    );
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let port = runtime.block_on(tls::serve(&certificates, {
        let asked = asked.clone();
        move |request| {
            const REPOSITORY: &str = "/marc-mora/GodRemote/releases";
            let path = request.split(' ').nth(1).unwrap_or_default();
            asked.lock().unwrap().push(path.to_string());
            let asset = path.strip_prefix(&format!("{REPOSITORY}/download/v{NEW}/"));
            let body: &[u8] = match asset {
                None if path == format!("{REPOSITORY}/latest") => {
                    return format!(
                        "HTTP/1.1 302 Found\r\nLocation: https://github.com{REPOSITORY}/tag/v{NEW}\
                         \r\nContent-Length: 0\r\n\r\n"
                    )
                    .into_bytes();
                }
                Some(MANIFEST) => &manifest,
                Some(SIGNATURE) => &signature,
                Some(name) if name == file => &package,
                _ => return b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
            };
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
            [head.as_bytes(), body].concat()
        }
    }));

    let display = common::start_xvfb(common::free_display(), "1280x800x24", &[]);
    let home = bench.dir.path().join("datos");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join("settings.json"),
        r#"{"idioma": "es", "avisar_versiones": true, "restaurar_pestanas": false}"#,
    )
    .unwrap();
    let output = bench.dir.path().join("salida.txt");
    let log = std::fs::File::create(&output).unwrap();
    let mut window = common::Killed(spawn(
        Command::new(&bench.program)
            .env("DISPLAY", display.name())
            .env("GODREMOTE_HOME", &home)
            .env("HOME", &home)
            .env("SSL_CERT_FILE", certificates.join("prueba.pem"))
            .env_remove("SSL_CERT_DIR")
            .env(
                godremote::update_check::SERVER_ENV,
                format!("https://localhost:{port}"),
            )
            .env(godremote::updater::manifest::KEYS_ENV, public_key())
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("XDG_RUNTIME_DIR")
            .env_remove("GODREMOTE_CAPTURA")
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log),
    ));
    let story = || {
        format!(
            "{}; ha pedido {:?}; ha dicho {:?}",
            bench.state(),
            asked.lock().unwrap(),
            std::fs::read_to_string(&output).unwrap_or_default()
        )
    };
    let wait = |what: &str, window: &mut common::Killed, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + 2 * PATIENCE;
        while !done() {
            if let Some(status) = window.0.try_wait().unwrap() {
                panic!("se ha cerrado ({status}) sin llegar a: {what}. {}", story());
            }
            assert!(Instant::now() < deadline, "no llegó: {what}. {}", story());
            std::thread::sleep(Duration::from_millis(100));
        }
    };

    // Se entera, la baja y la comprueba ella sola. La que hay sigue igual.
    wait("la versión nueva, lista", &mut window, &|| {
        bench.store.record().ready.is_some()
    });
    let ready = bench.store.record().ready.unwrap();
    assert_eq!((ready.version.as_str(), ready.file.as_str()), (NEW, file));
    assert!(bench.store.record().exit.is_none());

    // Al cerrar la ventana, la instala.
    let windows = std::cell::RefCell::new(Vec::new());
    wait("la ventana", &mut window, &|| {
        let found = Command::new("xdotool")
            .env("DISPLAY", display.name())
            .args(["search", "--class", "godremote"])
            .output()
            .unwrap();
        *windows.borrow_mut() = String::from_utf8_lossy(&found.stdout)
            .lines()
            .filter_map(|line| line.trim().parse::<u32>().ok())
            .collect();
        !windows.borrow().is_empty()
    });
    ask_to_close(display.number, &windows.borrow());
    let deadline = Instant::now() + 2 * PATIENCE;
    let status = loop {
        if let Some(status) = window.0.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "no se cierra. {}", story());
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(status.success(), "{status}. {}", story());
    assert_eq!(version_of(&bench.program), NEW, "{}", story());
    assert_eq!(bench.store.record().installed, NEW, "{}", story());
    // Sin volver a abrirse: eso solo se hace si se pide.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(bench.opened(), [""; 0], "{}", story());
    // Y no ha pedido nada más que lo que hacía falta.
    let mut asked = asked.lock().unwrap().clone();
    asked.dedup();
    assert_eq!(asked.len(), 4, "{asked:?}");
}

/// Pide a esas ventanas que se cierren, como el botón de un gestor de
/// ventanas (en esta pantalla no hay ninguno). Es un mensaje del protocolo
/// de X11, `WM_DELETE_WINDOW`, escrito a mano: xdotool no lo sabe mandar.
#[cfg(all(target_os = "linux", debug_assertions))]
fn ask_to_close(display: u32, windows: &[u32]) {
    use std::io::Read as _;
    let mut x = std::os::unix::net::UnixStream::connect(format!("/tmp/.X11-unix/X{display}"))
        .expect("la pantalla de la prueba");
    x.set_read_timeout(Some(PATIENCE)).unwrap();
    // Saludo: los números, con el byte bajo delante; versión 11.0 y sin clave.
    x.write_all(&[b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0])
        .unwrap();
    let mut head = [0u8; 8];
    x.read_exact(&mut head).unwrap();
    assert_eq!(head[0], 1, "la pantalla no acepta la conexión");
    let mut rest = vec![0u8; usize::from(u16::from_le_bytes([head[6], head[7]])) * 4];
    x.read_exact(&mut rest).unwrap();
    // `InternAtom`: el número con el que se conoce un nombre.
    let mut atom = |name: &str| -> [u8; 4] {
        let mut request = vec![16, 0];
        let words = 2 + name.len().div_ceil(4);
        request.extend((words as u16).to_le_bytes());
        request.extend((name.len() as u16).to_le_bytes());
        request.extend([0, 0]);
        request.extend(name.as_bytes());
        request.resize(words * 4, 0);
        x.write_all(&request).unwrap();
        let mut reply = [0u8; 32];
        x.read_exact(&mut reply).unwrap();
        assert_eq!(reply[0], 1, "InternAtom {name}");
        reply[8..12].try_into().unwrap()
    };
    let protocols = atom("WM_PROTOCOLS");
    let delete = atom("WM_DELETE_WINDOW");
    for window in windows {
        // `SendEvent` a quien creó la ventana, con un `ClientMessage` de 32
        // bits dentro.
        let mut request = vec![25, 0, 11, 0];
        request.extend(window.to_le_bytes());
        request.extend([0; 4]);
        request.extend([33, 32, 0, 0]);
        request.extend(window.to_le_bytes());
        request.extend(protocols);
        request.extend(delete);
        request.resize(44, 0);
        x.write_all(&request).unwrap();
    }
    // `GetInputFocus`: cuando contesta, lo de antes ya está hecho. (Si una
    // ventana ya no existía, llega antes su error.)
    x.write_all(&[43, 0, 1, 0]).unwrap();
    let mut reply = [0u8; 32];
    while reply[0] != 1 {
        x.read_exact(&mut reply).unwrap();
    }
}
