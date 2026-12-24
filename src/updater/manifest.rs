//! El fichero firmado de cada versión (`actualizacion.json`): qué paquetes
//! tiene, cuánto miden y su SHA-256.
//!
//! Lo hace y lo firma el CI al publicar (Ed25519, con `ssh-keygen -Y sign`),
//! y aquí se decide si vale. De nada de lo que se baja se hace caso antes de
//! comprobar la firma con una de las claves públicas que van dentro del
//! ejecutable: ni el certificado de github.com, ni el proxy por el que se
//! sale, ni la página de descargas cuentan para nada. Después se mira, por
//! este orden, que el formato se entienda, que hable de la versión que se
//! busca y que sea posterior a la que se está usando (una versión vieja,
//! aunque esté bien firmada, no se instala), y se elige el paquete de esta
//! edición, este sistema y el tipo del que salió esta copia.

use russh::keys::ssh_key::{Algorithm, PublicKey, SshSig};
use serde::Deserialize;

use crate::update_check::{is_newer, parse_version};

/// El fichero de cada versión y su firma.
pub const MANIFEST: &str = "actualizacion.json";
pub const SIGNATURE: &str = "actualizacion.json.sig";
/// Lo más que se lee de cualquiera de los dos.
pub const MAX_SIZE: usize = 256 * 1024;
/// Espacio de nombres de la firma: lo firmado para otra cosa con la misma
/// clave no vale aquí.
const NAMESPACE: &str = "godremote-actualizacion";
/// El formato que se entiende. Uno mayor es de una versión que cuenta las
/// cosas de otra manera: se avisa de ella y nada más.
const FORMAT: u64 = 1;
/// Lo más que puede medir un paquete (los de hoy no llegan a 40 MB).
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;

/// Las claves públicas de quien publica, tal como están en el repositorio.
const KEYS: &str = include_str!("../../empaquetado/claves-actualizacion.pub");

/// Solo en compilaciones de depuración: otras claves con las que comprobar
/// (el texto de un fichero como `claves-actualizacion.pub`), para probar el
/// recorrido entero sin la clave de verdad.
#[cfg(debug_assertions)]
pub const KEYS_ENV: &str = "GODREMOTE_PRUEBA_CLAVES";

/// Qué clase de paquete es.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// El instalador de Windows.
    Installer,
    /// El `.zip` de Windows.
    Zip,
    /// El `.tar.gz` de Linux y el de macOS.
    TarGz,
    /// El `.deb` de Linux.
    Deb,
    /// La imagen de disco de macOS, con la aplicación dentro.
    Dmg,
}

impl Kind {
    /// Como se llama en el fichero.
    fn code(self) -> &'static str {
        match self {
            Kind::Installer => "instalador",
            Kind::Zip => "zip",
            Kind::TarGz => "tar.gz",
            Kind::Deb => "deb",
            Kind::Dmg => "dmg",
        }
    }

    /// Cómo acaba el nombre de un paquete así.
    fn extension(self) -> &'static str {
        match self {
            Kind::Installer => ".exe",
            Kind::Zip => ".zip",
            Kind::TarGz => ".tar.gz",
            Kind::Deb => ".deb",
            Kind::Dmg => ".dmg",
        }
    }
}

/// Qué paquete se busca: la edición, el sistema y el tipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    /// `completa` o `reforzada`.
    pub edition: &'static str,
    /// `windows-x64`, `linux-x64` o `macos-universal`.
    pub system: &'static str,
    pub kind: Kind,
}

/// La edición de esta compilación, como se escribe en el fichero.
pub const EDITION: &str = if crate::HAS_EMBEDDED_RDP {
    "completa"
} else {
    "reforzada"
};

/// Un paquete de una versión, ya comprobado que lo ha publicado quien debe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub file: String,
    pub size: u64,
    /// En hexadecimal, en minúsculas.
    pub sha256: String,
}

/// Por qué no vale lo que se ha bajado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Sin firma, con una que no cuadra o hecha con otra clave.
    Signature,
    /// La firma es buena, pero el formato es de una versión posterior.
    NewerFormat,
    /// La firma es buena, pero no se entiende lo que dice.
    Malformed,
    /// Habla de otra versión, o de una que no es posterior a esta.
    Version,
    /// Esa versión no trae el paquete de esta copia.
    NoPackage,
}

/// Las claves públicas con las que se admite una versión.
#[derive(Debug, Clone, Default)]
pub struct Keys(Vec<PublicKey>);

impl Keys {
    /// Las que lleva dentro el ejecutable. Mientras no haya ninguna,
    /// GodRemote no instala nada por su cuenta.
    pub fn built_in() -> Self {
        #[cfg(debug_assertions)]
        if let Ok(text) = std::env::var(KEYS_ENV) {
            return Self::parse(&text);
        }
        Self::parse(KEYS)
    }

    /// Una por línea, en el formato de OpenSSH. Solo cuentan las Ed25519; lo
    /// demás (comentarios, líneas vacías, otra clase de clave) se salta.
    pub fn parse(text: &str) -> Self {
        Self(
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .filter_map(|line| PublicKey::from_openssh(line).ok())
                .filter(|key| key.algorithm() == Algorithm::Ed25519)
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// ¿Ha firmado esto alguna de las claves?
    fn signed(&self, message: &[u8], signature: &[u8]) -> bool {
        // (`verify` compara también la clave que dice la firma con la
        // nuestra, y el espacio de nombres.)
        SshSig::from_pem(signature).is_ok_and(|signature| {
            self.0
                .iter()
                .any(|key| key.verify(NAMESPACE, message, &signature).is_ok())
        })
    }
}

#[derive(Deserialize)]
struct Format {
    formato: u64,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    paquetes: Vec<Entry>,
}

/// Un paquete, tal como viene. (Los campos que no se conocen se ignoran.)
#[derive(Deserialize)]
struct Entry {
    edicion: String,
    sistema: String,
    tipo: String,
    fichero: String,
    tamano: u64,
    sha256: String,
}

/// Comprueba lo bajado y elige el paquete. `version` es la que se busca y
/// `running`, la que se está usando.
pub fn choose(
    manifest: &[u8],
    signature: &[u8],
    keys: &Keys,
    version: &str,
    running: &str,
    wanted: Wanted,
) -> Result<Package, Refused> {
    // Antes de la firma no se interpreta nada.
    if !keys.signed(manifest, signature) {
        return Err(Refused::Signature);
    }
    // El formato, aparte: en uno posterior puede haber cambiado lo demás.
    let format: Format = serde_json::from_slice(manifest).map_err(|_| Refused::Malformed)?;
    if format.formato > FORMAT {
        return Err(Refused::NewerFormat);
    }
    let manifest: Manifest = serde_json::from_slice(manifest).map_err(|_| Refused::Malformed)?;
    let same = parse_version(&manifest.version).is_some()
        && parse_version(&manifest.version) == parse_version(version);
    if !same || !is_newer(&manifest.version, running) {
        return Err(Refused::Version);
    }
    let mut packages = manifest.paquetes.iter().filter(|package| {
        package.edicion == wanted.edition
            && package.sistema == wanted.system
            && package.tipo == wanted.kind.code()
    });
    let package = packages.next().ok_or(Refused::NoPackage)?;
    // Dos paquetes para lo mismo: no se sabe cuál es.
    if packages.next().is_some() {
        return Err(Refused::Malformed);
    }
    let sha256 = package.sha256.to_ascii_lowercase();
    let valid = is_plain_name(&package.fichero)
        && package.fichero.ends_with(wanted.kind.extension())
        && (1..=MAX_PACKAGE).contains(&package.tamano)
        && sha256.len() == 64
        && sha256.bytes().all(|b| b.is_ascii_hexdigit());
    if !valid {
        return Err(Refused::Malformed);
    }
    Ok(Package {
        file: package.fichero.clone(),
        size: package.tamano,
        sha256,
    })
}

/// Un nombre de fichero sin nada raro: acaba en una ruta de este equipo, en
/// una dirección y en una orden.
fn is_plain_name(name: &str) -> bool {
    (1..=120).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

#[cfg(test)]
pub(super) mod tests {
    use russh::keys::ssh_key::PrivateKey;
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::keys::ssh_key::{HashAlg, LineEnding};

    use super::*;

    /// Una clave de pruebas, siempre la misma para el mismo número.
    pub fn key(seed: u8) -> PrivateKey {
        PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
    }

    pub fn keys(seeds: &[u8]) -> Keys {
        let text: Vec<String> = seeds.iter().map(|seed| public_line(*seed)).collect();
        Keys::parse(&text.join("\n"))
    }

    pub fn public_line(seed: u8) -> String {
        key(seed).public_key().to_openssh().unwrap()
    }

    pub fn sign_as(seed: u8, namespace: &str, message: &[u8]) -> Vec<u8> {
        key(seed)
            .sign(namespace, HashAlg::Sha512, message)
            .unwrap()
            .to_pem(LineEnding::LF)
            .unwrap()
            .into_bytes()
    }

    pub fn sign(seed: u8, message: &[u8]) -> Vec<u8> {
        sign_as(seed, NAMESPACE, message)
    }

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    const LINUX: Wanted = Wanted {
        edition: "completa",
        system: "linux-x64",
        kind: Kind::TarGz,
    };

    fn entry(edition: &str, system: &str, kind: &str, file: &str) -> serde_json::Value {
        serde_json::json!({
            "edicion": edition, "sistema": system, "tipo": kind,
            "fichero": file, "tamano": 1234, "sha256": SHA,
        })
    }

    /// Un fichero como el que publica el CI.
    fn manifest(version: &str) -> serde_json::Value {
        serde_json::json!({
            "formato": 1,
            "version": version,
            "un campo de más": {"que": "no molesta"},
            "paquetes": [
                entry("completa", "windows-x64", "instalador", "GodRemote-windows-x64-instalador.exe"),
                entry("completa", "windows-x64", "zip", "GodRemote-windows-x64.zip"),
                entry("completa", "linux-x64", "tar.gz", "GodRemote-linux-x64.tar.gz"),
                entry("completa", "linux-x64", "deb", "GodRemote_0.17.0_amd64.deb"),
                entry("completa", "macos-universal", "tar.gz", "GodRemote-macos-universal.tar.gz"),
                entry("completa", "macos-universal", "dmg", "GodRemote-macos-universal.dmg"),
                entry("reforzada", "linux-x64", "tar.gz", "GodRemote-ssh-reforzado-linux-x64.tar.gz"),
            ],
        })
    }

    /// Lo que se decide con `value` bien firmado.
    fn decide(value: &serde_json::Value, wanted: Wanted) -> Result<Package, Refused> {
        let bytes = serde_json::to_vec(value).unwrap();
        choose(
            &bytes,
            &sign(1, &bytes),
            &keys(&[1]),
            "0.17.0",
            "0.16.0",
            wanted,
        )
    }

    #[test]
    fn a_good_signature_gives_the_package_of_this_copy() {
        let bytes = serde_json::to_vec(&manifest("0.17.0")).unwrap();
        for (wanted, file) in [
            (LINUX, "GodRemote-linux-x64.tar.gz"),
            (
                Wanted {
                    kind: Kind::Deb,
                    ..LINUX
                },
                "GodRemote_0.17.0_amd64.deb",
            ),
            (
                Wanted {
                    edition: "reforzada",
                    ..LINUX
                },
                "GodRemote-ssh-reforzado-linux-x64.tar.gz",
            ),
            (
                Wanted {
                    system: "macos-universal",
                    ..LINUX
                },
                "GodRemote-macos-universal.tar.gz",
            ),
            (
                Wanted {
                    system: "macos-universal",
                    kind: Kind::Dmg,
                    ..LINUX
                },
                "GodRemote-macos-universal.dmg",
            ),
            (
                Wanted {
                    system: "windows-x64",
                    kind: Kind::Installer,
                    ..LINUX
                },
                "GodRemote-windows-x64-instalador.exe",
            ),
            (
                Wanted {
                    system: "windows-x64",
                    kind: Kind::Zip,
                    ..LINUX
                },
                "GodRemote-windows-x64.zip",
            ),
        ] {
            let package = choose(
                &bytes,
                &sign(1, &bytes),
                &keys(&[1]),
                "0.17.0",
                "0.16.0",
                wanted,
            )
            .unwrap();
            assert_eq!(package.file, file);
            assert_eq!((package.size, package.sha256.as_str()), (1234, SHA));
        }
    }

    #[test]
    fn only_the_keys_inside_the_program_count() {
        let bytes = serde_json::to_vec(&manifest("0.17.0")).unwrap();
        let check = |message: &[u8], signature: &[u8], keys: &Keys| {
            choose(message, signature, keys, "0.17.0", "0.16.0", LINUX).map(|_| ())
        };
        let good = sign(1, &bytes);
        assert_eq!(check(&bytes, &good, &keys(&[1])), Ok(()));
        // La segunda clave de la lista vale igual (así se cambia de clave).
        assert_eq!(check(&bytes, &sign(2, &bytes), &keys(&[1, 2])), Ok(()));

        // De otra clave, sin firma, o con cualquier cosa en su lugar.
        let refused = Err(Refused::Signature);
        assert_eq!(check(&bytes, &sign(2, &bytes), &keys(&[1])), refused);
        assert_eq!(check(&bytes, b"", &keys(&[1])), refused);
        assert_eq!(check(&bytes, b"<html>404</html>", &keys(&[1])), refused);
        // La firma de otra cosa, o para otro uso.
        assert_eq!(check(&bytes, &sign(1, b"otra cosa"), &keys(&[1])), refused);
        assert_eq!(
            check(&bytes, &sign_as(1, "git", &bytes), &keys(&[1])),
            refused
        );
        // Sin claves dentro no vale ninguna.
        assert_eq!(check(&bytes, &good, &Keys::default()), refused);

        // Un solo byte cambiado, en el fichero o en la firma.
        let mut tampered = bytes.clone();
        let at = tampered.len() / 2;
        tampered[at] ^= 1;
        assert_eq!(check(&tampered, &good, &keys(&[1])), refused);
        let text = String::from_utf8(good).unwrap();
        let at = text.len() / 2;
        let other = if text.as_bytes()[at] == b'A' {
            "B"
        } else {
            "A"
        };
        let mut broken = text.clone();
        broken.replace_range(at..at + 1, other);
        assert_eq!(check(&bytes, broken.as_bytes(), &keys(&[1])), refused);
    }

    /// Una firma hecha con `ssh-keygen -Y sign` (OpenSSH 9.6), que es quien
    /// firma en el CI. (La clave se hizo para esto y ya no existe.)
    const SIGNED: &str = r#"{"formato": 1, "version": "0.17.0", "paquetes": [
  {"edicion": "completa", "sistema": "linux-x64", "tipo": "tar.gz", "fichero": "GodRemote-linux-x64.tar.gz", "tamano": 1234, "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}
]}
"#;
    const SIGNED_BY: &str = "ssh-ed25519 \
        AAAAC3NzaC1lZDI1NTE5AAAAIJioNUKLPADAVWD8/AY/KRa7ZX9Dyq2ASeGGFRRYVr3O \
        solo para una prueba de GodRemote";
    const SIGNATURE_OF_IT: &str = "-----BEGIN SSH SIGNATURE-----
U1NIU0lHAAAAAQAAADMAAAALc3NoLWVkMjU1MTkAAAAgmKg1Qos8AMBVYPz8Bj8pFrtlf0
PKrYBJ4YYVFFhWvc4AAAAXZ29kcmVtb3RlLWFjdHVhbGl6YWNpb24AAAAAAAAABnNoYTUx
MgAAAFMAAAALc3NoLWVkMjU1MTkAAABAcL6PmvAtqd5GI3Fhg/6FTSYgHcVSfv1OaDGXWq
OItW9gB9iMMfokKgLHblaED0cfGXJisLrLt8RMwg1vJu0PDg==
-----END SSH SIGNATURE-----
";

    #[test]
    fn a_signature_made_with_ssh_keygen_is_good() {
        // El fichero de claves, con sus comentarios.
        let keys = Keys::parse(&format!("# Claves\n\n{SIGNED_BY}\n"));
        let check = |signature: &str| {
            choose(
                SIGNED.as_bytes(),
                signature.as_bytes(),
                &keys,
                "0.17.0",
                "0.16.0",
                LINUX,
            )
            .map(|package| package.size)
        };
        assert_eq!(check(SIGNATURE_OF_IT), Ok(1234));
        // Con finales de línea de Windows (alguien que los cambie por el
        // camino) sigue siendo la misma.
        assert_eq!(check(&SIGNATURE_OF_IT.replace('\n', "\r\n")), Ok(1234));
        assert_eq!(
            check(&SIGNATURE_OF_IT.replace("cL6P", "cL6Q")),
            Err(Refused::Signature)
        );
    }

    /// Lo mismo, con el `ssh-keygen` de este equipo: por si algún día cambia
    /// de formato.
    #[test]
    fn the_ssh_keygen_of_this_computer_signs_the_same_way() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(MANIFEST), SIGNED).unwrap();
        for args in [
            ["-q", "-t", "ed25519", "-N", "", "-f", "clave"].as_slice(),
            ["-Y", "sign", "-f", "clave", "-n", NAMESPACE, MANIFEST].as_slice(),
        ] {
            let result = std::process::Command::new("ssh-keygen")
                .current_dir(dir.path())
                .args(args)
                .stdin(std::process::Stdio::null())
                .output();
            match result {
                Ok(output) if output.status.success() => {}
                // (En Windows hay varios, y no todos dejan usar una clave
                // que está en la carpeta temporal.)
                other => {
                    eprintln!("OMITIDA: ssh-keygen {args:?}: {other:?}");
                    return;
                }
            }
        }
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
        let keys = Keys::parse(&read("clave.pub"));
        let signature = read(SIGNATURE);
        assert!(
            choose(
                SIGNED.as_bytes(),
                signature.as_bytes(),
                &keys,
                "0.17.0",
                "0.16.0",
                LINUX
            )
            .is_ok(),
            "{signature}"
        );
    }

    #[test]
    fn an_old_version_is_not_installed_however_well_signed() {
        let decide = |inside: &str, wanted: &str, running: &str| {
            let bytes = serde_json::to_vec(&manifest(inside)).unwrap();
            choose(
                &bytes,
                &sign(1, &bytes),
                &keys(&[1]),
                wanted,
                running,
                LINUX,
            )
            .map(|_| ())
        };
        assert_eq!(decide("0.17.0", "0.17.0", "0.16.0"), Ok(()));
        // La misma o una anterior.
        assert_eq!(decide("0.16.0", "0.16.0", "0.16.0"), Err(Refused::Version));
        assert_eq!(decide("0.15.0", "0.15.0", "0.16.0"), Err(Refused::Version));
        // La de otra versión, puesta en el sitio de la que se busca.
        assert_eq!(decide("0.16.5", "0.17.0", "0.16.0"), Err(Refused::Version));
        assert_eq!(decide("0.18.0", "0.17.0", "0.16.0"), Err(Refused::Version));
        assert_eq!(
            decide("cualquiera", "0.17.0", "0.16.0"),
            Err(Refused::Version)
        );
    }

    #[test]
    fn what_is_not_understood_is_refused() {
        // Un formato posterior: se sabe que lo es, aunque todo lo demás haya
        // cambiado.
        let newer = serde_json::json!({"formato": 2, "paquetes": "de otra manera"});
        assert_eq!(decide(&newer, LINUX), Err(Refused::NewerFormat));
        // Sin formato, sin paquetes, o algo que ni es JSON.
        assert_eq!(
            decide(&serde_json::json!({"version": "0.17.0"}), LINUX),
            Err(Refused::Malformed)
        );
        assert_eq!(
            decide(
                &serde_json::json!({"formato": 1, "version": "0.17.0"}),
                LINUX
            ),
            Err(Refused::Malformed)
        );
        let text = b"hola";
        assert_eq!(
            choose(text, &sign(1, text), &keys(&[1]), "0.17.0", "0.16.0", LINUX),
            Err(Refused::Malformed)
        );

        // No hay paquete para esta copia: otra edición, otro sistema u otro
        // tipo no valen en su lugar.
        let mut other = manifest("0.17.0");
        other["paquetes"] = serde_json::json!([
            entry(
                "reforzada",
                "linux-x64",
                "tar.gz",
                "GodRemote-ssh-reforzado-linux-x64.tar.gz"
            ),
            entry("completa", "linux-x64", "deb", "GodRemote_0.17.0_amd64.deb"),
            entry(
                "completa",
                "macos-universal",
                "tar.gz",
                "GodRemote-macos-universal.tar.gz"
            ),
        ]);
        assert_eq!(decide(&other, LINUX), Err(Refused::NoPackage));
        other["paquetes"] = serde_json::json!([]);
        assert_eq!(decide(&other, LINUX), Err(Refused::NoPackage));

        // Dos para lo mismo.
        let mut twice = manifest("0.17.0");
        twice["paquetes"] = serde_json::json!([
            entry(
                "completa",
                "linux-x64",
                "tar.gz",
                "GodRemote-linux-x64.tar.gz"
            ),
            entry(
                "completa",
                "linux-x64",
                "tar.gz",
                "GodRemote-linux-x64-2.tar.gz"
            ),
        ]);
        assert_eq!(decide(&twice, LINUX), Err(Refused::Malformed));
    }

    #[test]
    fn a_file_name_cannot_go_anywhere_else() {
        let with = |field: &str, value: serde_json::Value| {
            let mut one = manifest("0.17.0");
            let mut package = entry(
                "completa",
                "linux-x64",
                "tar.gz",
                "GodRemote-linux-x64.tar.gz",
            );
            package[field] = value;
            one["paquetes"] = serde_json::json!([package]);
            decide(&one, LINUX)
        };
        assert!(with("fichero", "otro.tar.gz".into()).is_ok());
        for name in [
            "",
            "../GodRemote.tar.gz",
            "a/b.tar.gz",
            "a\\b.tar.gz",
            "C:GodRemote.tar.gz",
            ".oculto.tar.gz",
            "-opcion.tar.gz",
            "con espacio.tar.gz",
            "con'comilla.tar.gz",
            "GodRemote.tar.gz\n",
            "GodRemote.tar.gz?x=1",
            // De otro tipo.
            "GodRemote.exe",
            "actualizacion.json",
        ] {
            assert_eq!(
                with("fichero", name.into()),
                Err(Refused::Malformed),
                "{name:?}"
            );
        }
        let long = format!("{}.tar.gz", "a".repeat(200));
        assert_eq!(with("fichero", long.into()), Err(Refused::Malformed));
        assert_eq!(with("tamano", 0.into()), Err(Refused::Malformed));
        assert_eq!(with("tamano", u64::MAX.into()), Err(Refused::Malformed));
        assert_eq!(with("tamano", (-1).into()), Err(Refused::Malformed));
        assert_eq!(with("sha256", "abc".into()), Err(Refused::Malformed));
        assert_eq!(
            with("sha256", "g".repeat(64).into()),
            Err(Refused::Malformed)
        );
    }

    #[test]
    fn the_key_file_is_read_and_only_ed25519_counts() {
        // El del repositorio se lee (hoy puede no llevar ninguna; las líneas
        // que no son comentarios tienen que ser claves que valgan).
        let lines = KEYS
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .count();
        assert_eq!(
            Keys::parse(KEYS).0.len(),
            lines,
            "hay una línea en empaquetado/claves-actualizacion.pub que no es una clave ed25519"
        );
        assert!(Keys::parse("# nada\n\n").is_empty());
        assert!(Keys::parse("esto no es una clave").is_empty());
        // Una RSA (o cualquier otra clase) no cuenta.
        assert!(
            Keys::parse(
                "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBHwf2HMM5TRXvo2SQJjsNkiDD5KqiiNjrGVv3UUh+mMT5RHxiRtOnlqvjhQtBq0VpmpCV/PwUdhOig4vkbqAcEc= x"
            )
            .is_empty()
        );
        assert_eq!(keys(&[1, 2]).0.len(), 2);
    }
}
