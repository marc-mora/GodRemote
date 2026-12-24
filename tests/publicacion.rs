//! Los guiones con los que se publica una versión (`empaquetado/`): que el
//! fichero de la actualización nombre los paquetes que se hacen de verdad, y
//! que salga firmado aunque la clave se pegue de cualquier manera, y no
//! salga si algo no cuadra.
//!
//! Se ejecutan tal cual, sobre una copia en una carpeta temporal. Lo que
//! `empaquetar.sh` llama solo en macOS y en Windows, aquí se finge: allí, los
//! paquetes los instala y los abre el CI (`empaquetado/probar.sh`).
#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::find_program;
use godremote::i18n::{Lang, translate};
use russh::keys::ssh_key::{Algorithm, PublicKey, SshSig};
use sha2::{Digest, Sha256};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Los paquetes de una versión, como los busca la aplicación: edición,
/// sistema, tipo y nombre. Las copias ya instaladas cuentan con ellos: no se
/// pueden cambiar sin más.
const PACKAGES: [&str; 12] = [
    "completa windows-x64 instalador GodRemote-windows-x64-instalador.exe",
    "completa windows-x64 zip GodRemote-windows-x64.zip",
    "completa linux-x64 deb GodRemote_{version}_amd64.deb",
    "completa linux-x64 tar.gz GodRemote-linux-x64.tar.gz",
    "completa macos-universal dmg GodRemote-macos-universal.dmg",
    "completa macos-universal tar.gz GodRemote-macos-universal.tar.gz",
    "reforzada windows-x64 instalador GodRemote-ssh-reforzado-windows-x64-instalador.exe",
    "reforzada windows-x64 zip GodRemote-ssh-reforzado-windows-x64.zip",
    "reforzada linux-x64 deb GodRemote-ssh-reforzado_{version}_amd64.deb",
    "reforzada linux-x64 tar.gz GodRemote-ssh-reforzado-linux-x64.tar.gz",
    "reforzada macos-universal dmg GodRemote-ssh-reforzado-macos-universal.dmg",
    "reforzada macos-universal tar.gz GodRemote-ssh-reforzado-macos-universal.tar.gz",
];

/// Cada uno con sus cuatro datos, para esta versión.
fn packages() -> impl Iterator<Item = [String; 4]> {
    PACKAGES.iter().map(|package| {
        let package = package.replace("{version}", VERSION);
        let mut fields = package.split(' ').map(str::to_string);
        std::array::from_fn(|_| fields.next().unwrap())
    })
}

/// Las órdenes que solo hay en macOS y en Windows: dejan un fichero donde se
/// les pide, y nada más.
const PRETEND: [(&str, &str); 7] = [
    ("sips", ""),
    ("iconutil", ""),
    ("codesign", ""),
    ("hdiutil", r#"echo dmg > "${!#}""#),
    ("7z", r#"echo zip > "$3""#),
    ("cygpath", r#"echo "$2""#),
    (
        "iscc",
        r#"for a in "$@"; do
             case "$a" in /DSalida=*) salida="${a#*=}" ;; /DFichero=*) fichero="${a#*=}" ;; esac
           done
           echo exe > "$salida/$fichero.exe""#,
    ),
];

/// La raíz del repositorio (la edición reforzada se compila en su carpeta).
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| dir.join("empaquetado").is_dir())
        .expect("la raíz del repositorio")
}

/// Sin estas herramientas no hay nada que probar. En el CI no pueden faltar.
fn has_tools() -> bool {
    let missing: Vec<&str> = ["bash", "jq", "ssh-keygen", "dpkg-deb", "tar"]
        .into_iter()
        .filter(|name| find_program(name).is_none())
        .collect();
    assert!(
        missing.is_empty() || std::env::var_os("GITHUB_ACTIONS").is_none(),
        "faltan {missing:?}"
    );
    if !missing.is_empty() {
        eprintln!("Se omite: faltan {missing:?}");
    }
    missing.is_empty()
}

/// Dónde se buscan las órdenes: antes que en el sistema, en `folder`.
fn search_path(folder: &Path) -> String {
    format!("{}:{}", folder.display(), std::env::var("PATH").unwrap())
}

/// Una orden de mentira.
fn pretend(folder: &Path, name: &str, body: &str) {
    let path = folder.join(name);
    fs::write(&path, format!("#!/bin/bash\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Una clave como las que hace quien publica: la privada y la pública.
fn new_key(kind: &str, passphrase: &str) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clave");
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", kind, "-N", passphrase, "-C", "GodRemote", "-f"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success());
    let read = |path: PathBuf| fs::read_to_string(path).unwrap();
    (read(path.clone()), read(path.with_extension("pub")))
}

/// Cómo ha terminado un guion.
struct Ran {
    code: Option<i32>,
    /// Todo lo que ha dicho.
    text: String,
    /// Lo que ha dejado en el resumen de la ejecución.
    summary: String,
}

/// Una copia de los guiones con sus propias claves públicas, y al lado la
/// carpeta con los paquetes.
struct Publication(tempfile::TempDir);

impl Publication {
    fn new(public_keys: &str) -> Self {
        let publication = Self(tempfile::tempdir().unwrap());
        for folder in ["empaquetado", "publicar", "tmp", "bin"] {
            fs::create_dir(publication.path(folder)).unwrap();
        }
        for file in ["Cargo.toml", "empaquetado/actualizacion.sh"] {
            fs::copy(root().join(file), publication.path(file)).unwrap();
        }
        let keys = publication.path("empaquetado/claves-actualizacion.pub");
        fs::write(keys, public_keys).unwrap();
        for [.., name] in packages() {
            fs::write(publication.path("publicar").join(&name), name).unwrap();
        }
        publication
    }

    /// Lo mismo, con el fichero ya hecho: solo falta firmarlo.
    fn ready(public_keys: &str) -> Self {
        let publication = Self::new(public_keys);
        let made = publication.run(&["hacer", "publicar"], None);
        assert_eq!(made.code, Some(0), "{}", made.text);
        publication
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// Ejecuta `actualizacion.sh` como lo hace el CI, con `secret` en el
    /// secreto del repositorio. La clave no puede salir ni en lo que dice ni
    /// quedarse en el disco.
    fn run(&self, args: &[&str], secret: Option<&str>) -> Ran {
        let summary = self.path("resumen.md");
        let _ = fs::remove_file(&summary);
        let mut command = Command::new("bash");
        command
            .arg("empaquetado/actualizacion.sh")
            .args(args)
            .current_dir(self.0.path())
            .env("PATH", search_path(&self.path("bin")))
            .env("TMPDIR", self.path("tmp"))
            .env("LC_ALL", "C.UTF-8")
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_STEP_SUMMARY", &summary)
            .env_remove("CLAVE_ACTUALIZACIONES");
        if let Some(secret) = secret {
            command.env("CLAVE_ACTUALIZACIONES", secret);
        }
        let output = command.output().unwrap();
        let mut text = String::from_utf8(output.stdout).unwrap();
        text.push_str(&String::from_utf8(output.stderr).unwrap());
        let summary = fs::read_to_string(summary).unwrap_or_default();
        for line in secret.unwrap_or_default().lines().map(str::trim) {
            let told = text.contains(line) || summary.contains(line);
            assert!(
                line.len() < 16 || line.contains("PRIVATE KEY") || !told,
                "la clave sale en el registro: {text} {summary}"
            );
        }
        let left: Vec<_> = fs::read_dir(self.path("tmp")).unwrap().collect();
        assert!(left.is_empty(), "queda algo en el disco: {left:?}");
        Ran {
            code: output.status.code(),
            text,
            summary,
        }
    }

    fn sign(&self, secret: &str) -> Ran {
        self.run(&["firmar", "publicar"], Some(secret))
    }

    fn manifest(&self) -> Vec<u8> {
        fs::read(self.path("publicar/actualizacion.json")).unwrap()
    }

    /// La firma, si la ha dejado.
    fn signature(&self) -> Option<String> {
        fs::read_to_string(self.path("publicar/actualizacion.json.sig")).ok()
    }
}

/// ¿Da por buena la firma la misma librería que usa la aplicación?
fn accepted(public_key: &str, message: &[u8], signature: &str) -> bool {
    let key = PublicKey::from_openssh(public_key.trim()).unwrap();
    let signature = SshSig::from_pem(signature).unwrap();
    key.verify("godremote-actualizacion", message, &signature)
        .is_ok()
}

#[test]
fn the_file_names_the_packages_that_are_made() {
    if !has_tools() {
        return;
    }
    let publication = Publication::new("");
    let folder = publication.path("publicar");
    fs::remove_dir_all(&folder).unwrap();
    let programs = publication.path("binarios");
    fs::create_dir(&programs).unwrap();
    for name in ["godremote", "godremote-reforzado"] {
        fs::write(programs.join(name), name).unwrap();
        fs::write(programs.join(format!("{name}.exe")), name).unwrap();
    }
    for (name, body) in PRETEND {
        pretend(&publication.path("bin"), name, body);
    }
    for system in ["linux", "macos", "windows"] {
        let output = Command::new("bash")
            .arg(root().join("empaquetado/empaquetar.sh"))
            .arg(system)
            .args([&programs, &folder])
            .env("PATH", search_path(&publication.path("bin")))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{system}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::write(folder.join("SHA256SUMS.txt"), "las sumas").unwrap();

    let tag = format!("v{VERSION}");
    let made = publication.run(&["hacer", "publicar", &tag], None);
    assert_eq!(made.code, Some(0), "{}", made.text);
    let bytes = publication.manifest();
    assert_eq!(bytes.last(), Some(&b'\n'));
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(manifest["formato"], 1);
    assert_eq!(manifest["version"], VERSION);
    let listed = manifest["paquetes"].as_array().unwrap();
    assert_eq!(listed.len(), PACKAGES.len());
    for (package, [edition, system, kind, name]) in listed.iter().zip(packages()) {
        let content = fs::read(folder.join(&name)).unwrap();
        let sum: String = Sha256::digest(&content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            *package,
            serde_json::json!({
                "edicion": edition, "sistema": system, "tipo": kind,
                "fichero": name, "tamano": content.len(), "sha256": sum,
            })
        );
    }

    // Y por dentro el programa se llama y está como espera la aplicación.
    let inside = |program: &str, option: &str, package: String| {
        let output = Command::new(program)
            .arg(option)
            .arg(folder.join(package))
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    for (name, id) in [
        ("GodRemote", "godremote"),
        ("GodRemote-ssh-reforzado", "godremote-reforzado"),
    ] {
        for system in ["linux-x64", "macos-universal"] {
            let files = inside("tar", "-tzf", format!("{name}-{system}.tar.gz"));
            assert!(files.contains(&format!("./{name}\n")), "{files}");
        }
        let files = inside("dpkg-deb", "-c", format!("{name}_{VERSION}_amd64.deb"));
        assert!(files.contains(&format!("./usr/bin/{id}\n")), "{files}");
    }
}

#[test]
fn a_package_that_is_missing_or_unknown_is_named() {
    if !has_tools() {
        return;
    }
    let publication = Publication::new("");
    let packages = publication.path("publicar");
    fs::remove_file(packages.join("GodRemote-windows-x64.zip")).unwrap();
    fs::write(packages.join("GodRemote-macos-universal.dmg"), "").unwrap();
    fs::write(packages.join("GodRemote-linux-arm64.tar.gz"), "nuevo").unwrap();
    let made = publication.run(&["hacer", "publicar"], None);
    assert_eq!(made.code, Some(1));
    let (missing, unknown) = made.text.split_once("No se conocen:").unwrap();
    assert!(missing.starts_with("::error "), "{missing}");
    assert!(missing.contains("GodRemote-windows-x64.zip"), "{missing}");
    assert!(
        missing.contains("GodRemote-macos-universal.dmg"),
        "{missing}"
    );
    assert!(!missing.contains("GodRemote-linux-x64.tar.gz"), "{missing}");
    assert!(
        unknown.contains("GodRemote-linux-arm64.tar.gz"),
        "{unknown}"
    );
    assert!(!packages.join("actualizacion.json").exists());
}

#[test]
fn the_tag_has_to_be_the_version_that_was_packed() {
    if !has_tools() {
        return;
    }
    let publication = Publication::new("");
    let made = publication.run(&["hacer", "publicar", "v99.0.0"], None);
    assert_eq!(made.code, Some(1));
    assert!(made.text.contains("v99.0.0"), "{}", made.text);
    assert!(made.text.contains(VERSION), "{}", made.text);
    assert!(!publication.path("publicar/actualizacion.json").exists());
}

#[test]
fn the_key_signs_however_it_was_pasted() {
    if !has_tools() {
        return;
    }
    let (key, public_key) = new_key("ed25519", "");
    // (Con comentarios y líneas vacías, como el fichero de verdad.)
    let publication = Publication::ready(&format!("# Un comentario\n\n{public_key}"));
    // De paso, que mientras está en el disco solo la lea su dueño.
    let seen = publication.path("permisos");
    let real = find_program("ssh-keygen").unwrap();
    pretend(
        &publication.path("bin"),
        "ssh-keygen",
        &format!(
            r#"stat -c %a "$TMPDIR"/*/clave >> '{}' 2> /dev/null
               exec '{}' "$@""#,
            seen.display(),
            real.display()
        ),
    );
    for (how, secret) in [
        ("tal cual", key.clone()),
        ("sin el último salto", key.trim_end().to_string()),
        ("con saltos de Windows", key.replace('\n', "\r\n")),
        (
            "con espacios",
            format!("\n  {}\n\n", key.replace('\n', " \n ")),
        ),
    ] {
        let signed = publication.sign(&secret);
        assert_eq!(signed.code, Some(0), "{how}: {}", signed.text);
        let manifest = publication.manifest();
        let signature = publication.signature().expect(how);
        assert!(accepted(&public_key, &manifest, &signature), "{how}");
        // Un solo byte distinto y ya no vale.
        let mut altered = manifest;
        altered[0] ^= 1;
        assert!(!accepted(&public_key, &altered, &signature), "{how}");
    }
    let seen = fs::read_to_string(seen).unwrap();
    assert!(
        !seen.is_empty() && seen.lines().all(|mode| mode == "600"),
        "{seen}"
    );
}

/// Así se cambia de clave: durante una versión valen las dos.
#[test]
fn any_of_the_public_keys_will_do() {
    if !has_tools() {
        return;
    }
    let (_, old) = new_key("ed25519", "");
    let (key, new) = new_key("ed25519", "");
    let publication = Publication::ready(&format!("{old}{new}").replace('\n', "\r\n"));
    let signed = publication.sign(&key);
    assert_eq!(signed.code, Some(0), "{}", signed.text);
    let signature = publication.signature().unwrap();
    assert!(accepted(&new, &publication.manifest(), &signature));
    assert!(!accepted(&old, &publication.manifest(), &signature));
}

#[test]
fn a_key_that_will_not_do_says_why_and_leaves_no_signature() {
    if !has_tools() {
        return;
    }
    let (key, public_key) = new_key("ed25519", "");
    let half: Vec<&str> = key.lines().take(3).collect();
    let mut holed: Vec<&str> = key.lines().collect();
    holed.remove(2);
    let publication = Publication::ready(&public_key);
    for (secret, why) in [
        (new_key("ed25519", "").0, "no es ninguna de las de"),
        (new_key("ed25519", "abretesesamo").0, "tiene contraseña"),
        (new_key("ecdsa", "").0, "es de tipo ecdsa-sha2-nistp256"),
        (public_key.clone(), "es la mitad pública"),
        (half.join("\n"), "no está entera"),
        (holed.join("\n"), "no se puede leer"),
        ("otra cosa".to_string(), "no está entera"),
    ] {
        // (La de una vez anterior tampoco puede quedarse.)
        fs::write(publication.path("publicar/actualizacion.json.sig"), "vieja").unwrap();
        let signed = publication.sign(&secret);
        assert_eq!(signed.code, Some(1), "{why}: {}", signed.text);
        assert!(signed.text.starts_with("::error "), "{}", signed.text);
        assert!(signed.text.contains(why), "{why}: {}", signed.text);
        assert!(signed.summary.contains(why), "{why}: {}", signed.summary);
        assert_eq!(publication.signature(), None, "{why}");
    }
}

#[test]
fn a_public_key_that_is_not_whole_is_not_skipped() {
    if !has_tools() {
        return;
    }
    let (key, public_key) = new_key("ed25519", "");
    let publication = Publication::ready(&format!("# Una\n{public_key}{}\n", &public_key[..50]));
    let signed = publication.sign(&key);
    assert_eq!(signed.code, Some(1), "{}", signed.text);
    assert!(signed.text.contains("La línea 3 de"), "{}", signed.text);
    assert_eq!(publication.signature(), None);
}

/// La versión sale igual, con sus paquetes: solo se avisa. Como el trabajo
/// sale en verde, el aviso va también en el resumen de la ejecución.
#[test]
fn without_a_key_it_warns_and_goes_on() {
    if !has_tools() {
        return;
    }
    let (key, public_key) = new_key("ed25519", "");
    for (public_keys, secret, why) in [
        (
            &*public_key,
            "",
            "no tiene el secreto CLAVE_ACTUALIZACIONES",
        ),
        (
            &*public_key,
            " \r\n",
            "no tiene el secreto CLAVE_ACTUALIZACIONES",
        ),
        ("# Ninguna\n", &*key, "no tiene ninguna clave"),
        ("", "", "no tiene el secreto CLAVE_ACTUALIZACIONES"),
    ] {
        let publication = Publication::ready(public_keys);
        fs::write(publication.path("publicar/actualizacion.json.sig"), "vieja").unwrap();
        let signed = publication.sign(secret);
        assert_eq!(signed.code, Some(0), "{why}: {}", signed.text);
        assert!(signed.text.starts_with("::warning "), "{}", signed.text);
        assert!(signed.text.contains(why), "{why}: {}", signed.text);
        assert!(signed.summary.contains(why), "{why}: {}", signed.summary);
        assert_eq!(publication.signature(), None, "{why}");
    }
}

/// Lo que ejecuta un paso del CI: su guion, tal cual.
fn step(name: &str) -> String {
    let workflow = fs::read_to_string(root().join(".github/workflows/ci.yml")).unwrap();
    let start = format!("- name: {name}\n");
    let (_, step) = workflow.split_once(&start).expect(name);
    let (_, script) = step.split_once("run: |\n").expect(name);
    let indent = script.len() - script.trim_start_matches(' ').len();
    script
        .lines()
        .take_while(|line| line.trim().is_empty() || line.len() - line.trim_start().len() >= indent)
        .map(|line| format!("{}\n", line.get(indent..).unwrap_or_default()))
        .collect()
}

/// Un `gh` con la Release en una carpeta. Hace lo mismo que el de verdad: no
/// sube nada si algún nombre ya está cogido (sin `--clobber`), y una subida
/// que se corta deja el nombre cogido y sin contenido.
const GH: &str = r#"
set -eu
cd "$GH_DE_MENTIRA"
[ "$1" = release ]; orden="$2"; shift 3
case "$orden" in
  view)
    if [ $# -gt 0 ]; then
      ( for f in publicado/*; do [ ! -e "$f" ] || jq -n --arg n "${f#*/}" '{name: $n, state: "uploaded"}'; done
        for f in cortado/*; do [ ! -e "$f" ] || jq -n --arg n "${f#*/}" '{name: $n, state: "starter"}'; done
      ) | jq -s --rawfile body notas '{assets: ., $body}' | jq -r "$4"
    fi ;;
  upload)
    encima=""; ficheros=()
    for a in "$@"; do if [ "$a" = --clobber ]; then encima=1; else ficheros+=("$a"); fi; done
    for f in "${ficheros[@]}"; do
      n="${f##*/}"
      if [ -z "$encima" ] && { [ -e "publicado/$n" ] || [ -e "cortado/$n" ]; }; then
        echo "asset under the same name already exists: [$n]" >&2; exit 1
      fi
    done
    for f in "${ficheros[@]}"; do
      n="${f##*/}"
      if [ -e "falla/$n" ]; then
        rm "falla/$n"; touch "cortado/$n"; echo "HTTP 502: Bad Gateway" >&2; exit 1
      fi
      echo "$n" >> subidos
      rm -f "cortado/$n"
      cp "$OLDPWD/$f" "publicado/$n"
    done ;;
  download) [ "$1 $3" = "--pattern --dir" ]; cp "publicado/$2" "$OLDPWD/$4/$2" ;;
  edit)
    [ "$1" = --notes-file ]
    if [ -e falla/notas ]; then rm falla/notas; echo "HTTP 502: Bad Gateway" >&2; exit 1; fi
    cp "$OLDPWD/$2" notas ;;
  *) echo "gh de mentira: $orden $*" >&2; exit 2 ;;
esac"#;

/// Si falla una subida, basta con repetir el trabajo: sube lo que falta y no
/// toca lo que ya está. (Al publicar no hay otra: sin él, tampoco hay firma, y
/// ninguna copia se actualiza sola.)
#[test]
fn publishing_again_finishes_what_was_left_halfway() {
    if !has_tools() {
        return;
    }
    let publication = Publication::new("");
    let script = publication.path("paso.sh");
    fs::write(&script, step("Publica los ejecutables")).unwrap();
    fs::create_dir_all(publication.path("docs/versiones")).unwrap();
    let notes = publication.path("docs/versiones/v9.9.9.md");
    fs::write(&notes, "Lo nuevo de la 9.9.9\n\nMuchas cosas.\n").unwrap();
    let github = publication.path("github");
    for folder in ["publicado", "cortado", "falla"] {
        fs::create_dir_all(github.join(folder)).unwrap();
    }
    fs::write(github.join("notas"), "Lo que puso GitHub").unwrap();
    pretend(&publication.path("bin"), "gh", GH);
    let run = || {
        let output = Command::new("bash")
            .arg("-e")
            .arg(&script)
            .current_dir(publication.0.path())
            .env("PATH", search_path(&publication.path("bin")))
            .env("GH_DE_MENTIRA", &github)
            .env("GITHUB_REF_NAME", "v9.9.9")
            .output()
            .unwrap();
        let mut text = String::from_utf8(output.stdout).unwrap();
        text.push_str(&String::from_utf8(output.stderr).unwrap());
        (output.status.success(), text)
    };
    let uploaded = || fs::read_to_string(github.join("subidos")).unwrap_or_default();

    // Se corta la tercera subida y, a la vez siguiente, las notas.
    let names: Vec<String> = packages().map(|[.., name]| name).collect();
    let mut sorted = names.clone();
    sorted.sort();
    fs::write(github.join("falla").join(&sorted[2]), "").unwrap();
    fs::write(github.join("falla/notas"), "").unwrap();
    let (fine, text) = run();
    assert!(!fine, "{text}");
    assert!(uploaded().lines().count() < names.len(), "{text}");

    // Repetir el trabajo lo termina. Las notas se pueden pegar a mano: si no
    // se dejan poner, se avisa y se sigue.
    let (fine, text) = run();
    assert!(fine, "{text}");
    assert!(text.contains("::warning::"), "{text}");
    for name in &names {
        let published = fs::read_to_string(github.join("publicado").join(name)).unwrap();
        assert_eq!(published, *name, "cada paquete contiene su nombre");
    }
    let mut times: Vec<String> = uploaded().lines().map(str::to_string).collect();
    times.sort();
    assert_eq!(times, sorted, "cada uno se sube una vez");

    // Otra vez: solo faltaban las notas, delante de lo que hubiera.
    let (fine, text) = run();
    assert!(fine, "{text}");
    assert_eq!(uploaded().lines().count(), names.len(), "{text}");
    let body = fs::read_to_string(github.join("notas")).unwrap();
    assert!(body.starts_with("Lo nuevo de la 9.9.9"), "{body}");
    assert!(body.trim_end().ends_with("Lo que puso GitHub"), "{body}");
    assert!(run().0);
    assert_eq!(fs::read_to_string(github.join("notas")).unwrap(), body);

    // Un paquete compilado otra vez no es el mismo: no se sustituye el que
    // ya puede haber bajado alguien.
    fs::write(publication.path("publicar").join(&names[0]), "otro").unwrap();
    let (fine, text) = run();
    assert!(!fine, "{text}");
    assert!(text.contains(&format!("::error::{}", names[0])), "{text}");
    let published = fs::read_to_string(github.join("publicado").join(&names[0])).unwrap();
    assert_eq!(published, names[0]);
}

/// Las del repositorio van dentro de los ejecutables: una línea mal pegada
/// los dejaría sin poder comprobar ninguna versión, y no se notaría.
#[test]
fn every_public_key_of_the_repository_is_usable() {
    let bytes = fs::read(root().join("empaquetado/claves-actualizacion.pub")).unwrap();
    let text = String::from_utf8(bytes).expect("claves-actualizacion.pub no es UTF-8");
    for (number, line) in text.lines().map(str::trim).enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let key = PublicKey::from_openssh(line);
        assert!(
            key.is_ok_and(|key| key.algorithm() == Algorithm::Ed25519),
            "la línea {} de empaquetado/claves-actualizacion.pub no es una clave Ed25519 entera",
            number + 1
        );
    }
}

/// Lo que solo se ejecuta al publicar, en otros sistemas: aquí se mira lo que
/// se estropea sin querer y no se vería hasta entonces.
#[test]
fn what_only_runs_when_publishing_is_in_order() {
    let folder = root().join("empaquetado");
    let syntax = Command::new("bash")
        .arg("-n")
        .arg(folder.join("probar.sh"))
        .output()
        .unwrap();
    assert!(syntax.status.success(), "{syntax:?}");
    // El bash de macOS toma por parte del nombre lo que no es ASCII: una
    // variable pegada a una comilla «así» necesita llaves, o es otra que no
    // existe.
    for name in ["empaquetar.sh", "probar.sh", "actualizacion.sh"] {
        let script = fs::read_to_string(folder.join(name)).unwrap();
        for text in script.split('$').skip(1) {
            let rest = text.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
            let bare = rest.len() < text.len() && rest.starts_with(|c: char| !c.is_ascii());
            assert!(!bare, "{name}: ${text:.30}");
        }
    }
    let read = |name: &str| fs::read(folder.join("windows").join(name)).unwrap();

    // El instalador busca el mutex de la aplicación (`GodRemote.` y el
    // identificador) y vuelve a abrirla si se le pide.
    let installer = String::from_utf8(read("instalador.iss")).unwrap();
    for line in [
        "AppId=GodRemote.{#Identificador}",
        "AppMutex=GodRemote.{#Identificador}",
        r#"Filename: "{app}\{#Ejecutable}"; Flags: nowait skipifnotsilent; Check: Reabrir"#,
        "Result := ExpandConstant('{param:REABRIR|0}') = '1';",
    ] {
        assert!(
            installer.lines().any(|found| found.trim() == line),
            "falta {line}"
        );
    }

    // PowerShell 5.1 lee un guion sin marca como ANSI.
    assert!(read("probar.ps1").is_ascii());

    // Y el instalador, los avisos: con la marca, UTF-8. Dicen dónde se
    // apaga lo que hace la aplicación por su cuenta, como se llama allí.
    for (name, lang) in [("aviso-es.txt", Lang::Es), ("aviso-en.txt", Lang::En)] {
        let notice = String::from_utf8(read(name)).unwrap();
        assert!(notice.starts_with('\u{feff}'), "{name}: sin la marca");
        let lines = notice.matches('\n').count();
        assert_eq!(notice.matches("\r\n").count(), lines, "{name}: saltos");
        let place = ["Ajustes", "General", "Actualizaciones"]
            .map(|text| translate(lang, text))
            .join(" > ");
        assert!(notice.contains(&place), "{name}: no dice {place}");
    }
}
