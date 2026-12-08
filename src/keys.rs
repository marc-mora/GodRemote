//! Gestión de claves SSH: listado, generación e importación.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use russh::keys::ssh_key::{
    self, Algorithm, Certificate, EcdsaCurve, HashAlg, LineEnding, PrivateKey,
};

use crate::i18n::tr;
use crate::trf;

#[derive(Debug, Clone, PartialEq)]
pub struct KeyInfo {
    pub path: PathBuf,
    pub algorithm: String,
    pub fingerprint: String,
    pub comment: String,
    pub encrypted: bool,
    /// Clave pública en formato `authorized_keys` (vacía si no se pudo leer).
    pub public_openssh: String,
    /// Certificado OpenSSH que la acompaña (`<clave>-cert.pub`), si lo hay.
    pub certificate: Option<CertInfo>,
    /// Es de una llave de seguridad FIDO2 (`sk-ssh-ed25519`, `sk-ecdsa`): el
    /// fichero solo guarda una referencia, y quien firma es la llave.
    pub security_key: bool,
}

/// `true` si el algoritmo es de una llave de seguridad FIDO2.
pub fn is_security_key(algorithm: &Algorithm) -> bool {
    matches!(
        algorithm,
        Algorithm::SkEd25519 | Algorithm::SkEcdsaSha2NistP256
    )
}

/// Nombre corto de un algoritmo de llave de seguridad: «Ed25519», «ECDSA
/// P-256». `None` si no es de una llave de seguridad.
pub fn security_key_label(algorithm: &str) -> Option<&'static str> {
    if algorithm.starts_with("sk-ssh-ed25519") {
        Some("Ed25519")
    } else if algorithm.starts_with("sk-ecdsa-sha2-nistp256") {
        Some("ECDSA P-256")
    } else {
        None
    }
}

/// Datos de un certificado OpenSSH (`…-cert.pub`), para mostrarlos.
#[derive(Debug, Clone, PartialEq)]
pub struct CertInfo {
    pub path: PathBuf,
    /// Identidad («key id») que le puso la autoridad al firmarlo.
    pub key_id: String,
    pub serial: u64,
    /// Es un certificado de host: no sirve para entrar como usuario.
    pub host: bool,
    /// Usuarios («principales») para los que vale; vacío si vale para todos.
    pub principals: Vec<String>,
    /// Validez, en segundos desde 1970 (`u64::MAX`: no caduca).
    pub valid_after: u64,
    pub valid_before: u64,
    /// Autoridad (CA) que lo firmó.
    pub ca_algorithm: String,
    pub ca_fingerprint: String,
    /// Huella de la clave que certifica.
    pub key_fingerprint: String,
}

/// Si un certificado se puede usar en un momento dado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertValidity {
    NotYetValid,
    Valid,
    Expired,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Fecha y hora locales de un instante en segundos desde 1970.
fn format_time(secs: u64) -> String {
    i64::try_from(secs)
        .ok()
        .and_then(|secs| chrono::DateTime::from_timestamp(secs, 0))
        .map(|utc| {
            utc.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| tr("una fecha fuera de rango").into())
}

impl CertInfo {
    /// Los datos de un certificado ya leído (de `path`, o del agente).
    pub fn from_certificate(path: &Path, cert: &Certificate) -> Self {
        Self {
            path: path.to_path_buf(),
            key_id: cert.key_id().to_string(),
            serial: cert.serial(),
            host: cert.cert_type().is_host(),
            principals: cert.valid_principals().to_vec(),
            valid_after: cert.valid_after(),
            valid_before: cert.valid_before(),
            ca_algorithm: cert.signature_key().algorithm().to_string(),
            ca_fingerprint: cert
                .signature_key()
                .fingerprint(HashAlg::Sha256)
                .to_string(),
            key_fingerprint: cert.public_key().fingerprint(HashAlg::Sha256).to_string(),
        }
    }

    /// Como OpenSSH: vale desde `valid_after` (incluido) hasta `valid_before`.
    pub fn validity_at(&self, now: u64) -> CertValidity {
        if now < self.valid_after {
            CertValidity::NotYetValid
        } else if now >= self.valid_before {
            CertValidity::Expired
        } else {
            CertValidity::Valid
        }
    }

    pub fn validity(&self) -> CertValidity {
        self.validity_at(unix_now())
    }

    /// «válido hasta el 2027-01-01 10:00», «caducó el…», «no caduca»…
    pub fn validity_text(&self) -> String {
        self.validity_text_at(unix_now())
    }

    pub fn validity_text_at(&self, now: u64) -> String {
        match self.validity_at(now) {
            CertValidity::NotYetValid => {
                trf!(
                    "no vale hasta el {date}",
                    date = format_time(self.valid_after)
                )
            }
            CertValidity::Expired => {
                trf!("caducó el {date}", date = format_time(self.valid_before))
            }
            CertValidity::Valid if self.valid_before == u64::MAX => tr("no caduca").into(),
            CertValidity::Valid => trf!(
                "válido hasta el {date}",
                date = format_time(self.valid_before)
            ),
        }
    }

    /// Los principales, separados por comas («cualquiera» si no los limita).
    pub fn principals_text(&self) -> String {
        if self.principals.is_empty() {
            tr("cualquiera").into()
        } else {
            self.principals.join(", ")
        }
    }
}

/// Ruta donde OpenSSH busca el certificado de una clave: `<clave>-cert.pub`.
pub fn cert_path_for(key: &Path) -> PathBuf {
    let mut path = key.as_os_str().to_owned();
    path.push("-cert.pub");
    PathBuf::from(path)
}

/// Niveles de certificado dentro de certificado que se toleran al leer uno.
/// Uno legítimo tiene un solo nivel (su CA es una clave normal); sin límite,
/// un fichero retorcido agotaría la pila al descodificarlo.
const MAX_CERT_NESTING: usize = 8;

/// Lee un certificado OpenSSH de un fichero `…-cert.pub`.
pub fn read_cert(path: &Path) -> Result<(Certificate, CertInfo)> {
    use base64::Engine;
    let meta = std::fs::metadata(path).with_context(|| could_not_read(path))?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        bail!("{}", not_a_certificate(path));
    }
    let text = std::fs::read_to_string(path).with_context(|| could_not_read(path))?;
    let text = text.trim();
    let blob = text
        .split_whitespace()
        .nth(1)
        .and_then(|b64| base64::engine::general_purpose::STANDARD.decode(b64).ok())
        .unwrap_or_default();
    const MARKER: &[u8] = b"-cert-v01@";
    let nesting = blob.windows(MARKER.len()).filter(|w| *w == MARKER).count();
    if nesting == 0 || nesting > MAX_CERT_NESTING {
        bail!("{}", not_a_certificate(path));
    }
    let cert = Certificate::from_openssh(text).map_err(|e| {
        anyhow::anyhow!(
            "{}",
            trf!(
                "{path} no es un certificado OpenSSH válido: {e}",
                path = path.display(),
                e
            )
        )
    })?;
    let info = CertInfo::from_certificate(path, &cert);
    Ok((cert, info))
}

fn could_not_read(path: &Path) -> String {
    trf!("No se pudo leer {path}", path = path.display())
}

fn not_a_certificate(path: &Path) -> String {
    trf!("{path} no es un certificado OpenSSH", path = path.display())
}

/// Datos del certificado que acompaña a una clave, si existe y se entiende.
fn neighbour_cert(key: &Path) -> Option<CertInfo> {
    let path = cert_path_for(key);
    read_cert(&path).ok().map(|(_, info)| info)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAlgorithm {
    Ed25519,
    EcdsaP256,
    EcdsaP384,
}

impl KeyAlgorithm {
    pub const ALL: [KeyAlgorithm; 3] = [
        KeyAlgorithm::Ed25519,
        KeyAlgorithm::EcdsaP256,
        KeyAlgorithm::EcdsaP384,
    ];

    pub fn label(self) -> &'static str {
        match self {
            KeyAlgorithm::Ed25519 => tr("Ed25519 (recomendado)"),
            KeyAlgorithm::EcdsaP256 => "ECDSA P-256",
            KeyAlgorithm::EcdsaP384 => "ECDSA P-384",
        }
    }

    fn to_ssh(self) -> Algorithm {
        match self {
            KeyAlgorithm::Ed25519 => Algorithm::Ed25519,
            KeyAlgorithm::EcdsaP256 => Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP256,
            },
            KeyAlgorithm::EcdsaP384 => Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP384,
            },
        }
    }
}

/// Directorios donde se buscan claves: `~/.ssh` y la carpeta propia.
pub fn search_dirs() -> Vec<PathBuf> {
    vec![
        crate::paths::home_dir().join(".ssh"),
        crate::paths::keys_dir(),
    ]
}

fn looks_like_private_key(text: &str) -> bool {
    let t = text.trim_start();
    (t.starts_with("-----BEGIN ") && t.contains("PRIVATE KEY-----"))
        || t.starts_with("PuTTY-User-Key-File-")
}

/// Largo máximo del texto de una clave privada, pegada o en un fichero.
/// Una clave normal no pasa de unos pocos kilobytes.
pub const MAX_KEY_BYTES: usize = 64 * 1024;

/// `true` si el texto de una clave privada está cifrado con passphrase (su
/// parte secreta no se puede leer sin ella).
pub fn text_is_encrypted(text: &str) -> bool {
    if let Ok(key) = PrivateKey::from_openssh(text) {
        return key.is_encrypted();
    }
    text.contains("ENCRYPTED")
        || text
            .lines()
            .any(|l| l.starts_with("Encryption:") && !l.contains("none"))
}

/// Formato en el que viene escrita una clave privada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFormat {
    /// `-----BEGIN OPENSSH PRIVATE KEY-----`.
    OpenSsh,
    /// PEM clásico (`BEGIN RSA/EC/PRIVATE KEY`, PKCS#8).
    Pem,
    /// PuTTY (`.ppk`).
    Putty,
}

impl KeyFormat {
    /// Nombre del formato para enseñarlo (son nombres propios: no se
    /// traducen).
    pub fn label(self) -> &'static str {
        match self {
            KeyFormat::OpenSsh => "OpenSSH",
            KeyFormat::Pem => "PEM",
            KeyFormat::Putty => "PuTTY (.ppk)",
        }
    }

    /// El formato que anuncian las primeras líneas del texto.
    fn of(text: &str) -> Option<Self> {
        let t = text.trim_start();
        if t.starts_with("PuTTY-User-Key-File-") {
            Some(KeyFormat::Putty)
        } else if t.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----") {
            Some(KeyFormat::OpenSsh)
        } else if t.starts_with("-----BEGIN ") && t.contains("PRIVATE KEY-----") {
            Some(KeyFormat::Pem)
        } else {
            None
        }
    }
}

/// Lo que se sabe de una clave privada pegada como texto, sin fichero.
#[derive(Debug, Clone, PartialEq)]
pub struct PastedKey {
    pub format: KeyFormat,
    pub algorithm: String,
    pub fingerprint: String,
    pub comment: String,
    pub encrypted: bool,
    /// Clave pública en formato `authorized_keys` (vacía si no se ha podido
    /// sacar, como en una PEM o una `.ppk` cifradas).
    pub public_openssh: String,
    /// Es de una llave de seguridad FIDO2: el texto solo es una referencia,
    /// y quien firma es la llave (no sirve pegada).
    pub security_key: bool,
}

impl PastedKey {
    /// «Ed25519, cifrada (OpenSSH)», para enseñar de qué clave se trata.
    pub fn describe(&self) -> String {
        let algorithm = &self.algorithm;
        let format = self.format.label();
        if self.encrypted {
            trf!(
                "{algorithm}, cifrada ({format})",
                algorithm,
                format = format.to_string()
            )
        } else {
            trf!(
                "{algorithm}, sin passphrase ({format})",
                algorithm,
                format = format.to_string()
            )
        }
    }
}

/// Comprueba que un texto pegado es de verdad una clave privada y dice de
/// qué tipo es y si lleva passphrase. Falla si no lo es (o si no se puede
/// usar así).
pub fn inspect_text(text: &str) -> Result<PastedKey> {
    if text.trim().is_empty() {
        bail!("{}", tr("Pega el texto de la clave privada"));
    }
    if text.len() > MAX_KEY_BYTES {
        bail!(
            "{}",
            trf!(
                "El texto es demasiado largo para una clave privada (más de {max} KiB)",
                max = MAX_KEY_BYTES / 1024
            )
        );
    }
    let Some(format) = KeyFormat::of(text) else {
        bail!(
            "{}",
            tr(
                "Eso no es una clave privada: debe empezar por «-----BEGIN …PRIVATE KEY-----» o \
                «PuTTY-User-Key-File-»"
            )
        );
    };
    // En OpenSSH la parte pública se lee aunque esté cifrada.
    if let Ok(key) = PrivateKey::from_openssh(text) {
        let public = key.public_key();
        return finish(PastedKey {
            format,
            algorithm: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            comment: key.comment().to_string(),
            encrypted: key.is_encrypted(),
            public_openssh: public.to_openssh().unwrap_or_default(),
            security_key: is_security_key(&key.algorithm()),
        });
    }
    // PEM antiguo y PuTTY: si no está cifrada, se lee entera.
    if let Ok(key) = russh::keys::decode_secret_key(text, None) {
        return finish(PastedKey {
            format,
            algorithm: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            comment: key.comment().to_string(),
            encrypted: false,
            public_openssh: key.public_key().to_openssh().unwrap_or_default(),
            security_key: is_security_key(&key.algorithm()),
        });
    }
    // Cifrada: sin la passphrase no se sabe más que el formato. Si no lo
    // está, es que el texto está roto.
    if !text_is_encrypted(text) {
        bail!(
            "{}",
            trf!(
                "El texto parece una clave {format} pero no se puede leer: ¿está completo?",
                format = format.label().to_string()
            )
        );
    }
    finish(PastedKey {
        format,
        algorithm: tr("desconocido").into(),
        fingerprint: String::new(),
        comment: String::new(),
        encrypted: true,
        public_openssh: String::new(),
        security_key: false,
    })
}

/// Rechaza las claves que no sirven pegadas (una llave de seguridad firma
/// ella misma, a través del agente).
fn finish(key: PastedKey) -> Result<PastedKey> {
    if key.security_key {
        bail!(
            "{}",
            tr(
                "Es la referencia a una llave de seguridad FIDO2: no se puede pegar, se usa con el \
                agente SSH"
            )
        );
    }
    Ok(key)
}

/// Comprueba que la passphrase abre de verdad una clave pegada cifrada.
/// `Ok(())` también si la clave no está cifrada (no hace falta).
pub fn check_passphrase(text: &str, passphrase: &str) -> Result<()> {
    if !text_is_encrypted(text) {
        return Ok(());
    }
    if passphrase.is_empty() {
        bail!("{}", tr("La clave está cifrada: escribe su passphrase"));
    }
    russh::keys::decode_secret_key(text, Some(passphrase))
        .map(|_| ())
        .map_err(|_| anyhow::anyhow!("{}", tr("La passphrase no abre esta clave")))
}

/// Lee la información de una clave privada sin necesidad de descifrarla.
pub fn inspect(path: &Path) -> Option<KeyInfo> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    if !looks_like_private_key(&text) {
        return None;
    }

    // Formato OpenSSH: la parte pública es legible aunque esté cifrada.
    if let Ok(key) = PrivateKey::from_openssh(&text) {
        let public = key.public_key();
        return Some(KeyInfo {
            path: path.to_path_buf(),
            algorithm: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            comment: key.comment().to_string(),
            encrypted: key.is_encrypted(),
            public_openssh: public.to_openssh().unwrap_or_default(),
            certificate: neighbour_cert(path),
            security_key: is_security_key(&key.algorithm()),
        });
    }

    // Otros formatos (PEM antiguo, PPK): se intenta sin passphrase.
    match russh::keys::decode_secret_key(&text, None) {
        Ok(key) => Some(KeyInfo {
            path: path.to_path_buf(),
            algorithm: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            comment: key.comment().to_string(),
            encrypted: false,
            public_openssh: key.public_key().to_openssh().unwrap_or_default(),
            certificate: neighbour_cert(path),
            security_key: is_security_key(&key.algorithm()),
        }),
        Err(_) => {
            // Cifrada: se intenta completar con el `.pub` vecino.
            let mut pub_path = path.as_os_str().to_owned();
            pub_path.push(".pub");
            let public = std::fs::read_to_string(PathBuf::from(pub_path))
                .ok()
                .and_then(|s| ssh_key::PublicKey::from_openssh(s.trim()).ok());
            Some(KeyInfo {
                path: path.to_path_buf(),
                algorithm: public
                    .as_ref()
                    .map(|p| p.algorithm().to_string())
                    .unwrap_or_else(|| tr("desconocido").into()),
                fingerprint: public
                    .as_ref()
                    .map(|p| p.fingerprint(HashAlg::Sha256).to_string())
                    .unwrap_or_default(),
                comment: public
                    .as_ref()
                    .map(|p| p.comment().to_string())
                    .unwrap_or_default(),
                encrypted: true,
                security_key: public
                    .as_ref()
                    .is_some_and(|p| is_security_key(&p.algorithm())),
                public_openssh: public.and_then(|p| p.to_openssh().ok()).unwrap_or_default(),
                certificate: neighbour_cert(path),
            })
        }
    }
}

/// Lista todas las claves privadas encontradas en los directorios de búsqueda.
pub fn list() -> Vec<KeyInfo> {
    list_in(&search_dirs())
}

pub fn list_in(dirs: &[PathBuf]) -> Vec<KeyInfo> {
    let mut out = vec![];
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.extension().is_some_and(|e| e == "pub") {
                continue;
            }
            if let Some(info) = inspect(&path) {
                out.push(info);
            }
        }
    }
    out
}

fn valid_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        && !name.ends_with(".pub")
}

/// Genera un par de claves en `dir/name` (+ `.pub`). No sobrescribe.
pub fn generate(
    dir: &Path,
    name: &str,
    algorithm: KeyAlgorithm,
    comment: &str,
    passphrase: Option<&str>,
) -> Result<KeyInfo> {
    if !valid_file_name(name) {
        bail!("{}", tr("Nombre de fichero no válido"));
    }
    let path = dir.join(name);
    if path.exists() {
        bail!("{}", trf!("Ya existe {path}", path = path.display()));
    }
    let mut rng = rand::rng();
    let mut key = PrivateKey::random(&mut rng, algorithm.to_ssh())
        .map_err(|e| anyhow::anyhow!("{}", trf!("no se pudo generar la clave: {e}", e)))?;
    key.set_comment(comment);
    let public = key.public_key().to_openssh()?;
    let to_write = match passphrase.filter(|p| !p.is_empty()) {
        Some(pass) => key.encrypt(&mut rng, pass)?,
        None => key,
    };
    let pem = to_write.to_openssh(LineEnding::LF)?;
    crate::paths::write_private(&path, pem.as_bytes())
        .with_context(|| trf!("escribiendo {path}", path = path.display()))?;
    let mut pub_path = path.as_os_str().to_owned();
    pub_path.push(".pub");
    std::fs::write(PathBuf::from(pub_path), format!("{public}\n"))?;
    inspect(&path).context(tr("la clave generada no se pudo releer"))
}

/// Copia una clave existente a la carpeta de claves de GodRemote.
pub fn import(source: &Path, dest_dir: &Path) -> Result<KeyInfo> {
    if inspect(source).is_none() {
        bail!(
            "{}",
            trf!(
                "{path} no parece una clave privada SSH",
                path = source.display()
            )
        );
    }
    let name = source
        .file_name()
        .context(tr("ruta sin nombre de fichero"))?
        .to_owned();
    let dest = dest_dir.join(&name);
    if dest.exists() {
        bail!("{}", trf!("Ya existe {path}", path = dest.display()));
    }
    let data = std::fs::read(source)?;
    crate::paths::write_private(&dest, &data)?;
    let mut src_pub = source.as_os_str().to_owned();
    src_pub.push(".pub");
    if let Ok(public) = std::fs::read(PathBuf::from(src_pub)) {
        let mut dest_pub = dest.as_os_str().to_owned();
        dest_pub.push(".pub");
        let _ = std::fs::write(PathBuf::from(dest_pub), public);
    }
    // Y su certificado, si lo tiene al lado.
    if let Ok(cert) = std::fs::read(cert_path_for(source)) {
        let _ = std::fs::write(cert_path_for(&dest), cert);
    }
    inspect(&dest).context(tr("la clave importada no se pudo releer"))
}

/// Borra una clave privada, su `.pub` y su certificado (`-cert.pub`).
pub fn delete(path: &Path) -> Result<()> {
    std::fs::remove_file(path).with_context(|| trf!("borrando {path}", path = path.display()))?;
    let mut pub_path = path.as_os_str().to_owned();
    pub_path.push(".pub");
    let _ = std::fs::remove_file(PathBuf::from(pub_path));
    let _ = std::fs::remove_file(cert_path_for(path));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_list_import_delete() {
        let dir = tempfile::tempdir().unwrap();
        let plain = generate(dir.path(), "id_test", KeyAlgorithm::Ed25519, "yo@pc", None).unwrap();
        assert!(!plain.encrypted);
        assert_eq!(plain.comment, "yo@pc");
        assert!(plain.fingerprint.starts_with("SHA256:"));
        assert!(plain.public_openssh.starts_with("ssh-ed25519 "));

        let enc = generate(
            dir.path(),
            "id_enc",
            KeyAlgorithm::EcdsaP256,
            "",
            Some("frase"),
        )
        .unwrap();
        assert!(enc.encrypted);
        // La cifrada solo se abre con la passphrase correcta.
        assert!(russh::keys::load_secret_key(&enc.path, None).is_err());
        assert!(russh::keys::load_secret_key(&enc.path, Some("mala")).is_err());
        assert!(russh::keys::load_secret_key(&enc.path, Some("frase")).is_ok());

        // No se sobrescribe una clave existente.
        assert!(generate(dir.path(), "id_test", KeyAlgorithm::Ed25519, "", None).is_err());
        assert!(generate(dir.path(), "../x", KeyAlgorithm::Ed25519, "", None).is_err());

        std::fs::write(dir.path().join("notas.txt"), "hola").unwrap();
        let listed = list_in(&[dir.path().to_path_buf()]);
        assert_eq!(listed.len(), 2);

        let other = tempfile::tempdir().unwrap();
        let imported = import(&plain.path, other.path()).unwrap();
        assert_eq!(imported.fingerprint, plain.fingerprint);
        assert!(other.path().join("id_test.pub").exists());
        assert!(import(&dir.path().join("notas.txt"), other.path()).is_err());

        delete(&imported.path).unwrap();
        assert!(list_in(&[other.path().to_path_buf()]).is_empty());
    }

    /// Firma un certificado de usuario para `key` con la autoridad `ca`.
    fn issue(ca: &Path, key: &KeyInfo, valid_after: u64, valid_before: u64) -> Certificate {
        use russh::keys::ssh_key::certificate::{Builder, CertType};
        let ca = russh::keys::load_secret_key(ca, None).unwrap();
        let public = ssh_key::PublicKey::from_openssh(&key.public_openssh).unwrap();
        let mut builder = Builder::new_with_random_nonce(
            &mut rand::rng(),
            public.key_data().clone(),
            valid_after,
            valid_before,
        )
        .unwrap();
        builder.serial(7).unwrap();
        builder.key_id("ana@empresa").unwrap();
        builder.cert_type(CertType::User).unwrap();
        builder.valid_principal("ana").unwrap();
        builder.valid_principal("root").unwrap();
        builder.sign(&ca).unwrap()
    }

    #[test]
    fn certificate_next_to_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let ca = generate(dir.path(), "ca", KeyAlgorithm::Ed25519, "", None).unwrap();
        let key = generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        assert_eq!(key.certificate, None);
        let cert_path = cert_path_for(&key.path);
        assert_eq!(cert_path, dir.path().join("id-cert.pub"));

        let now = unix_now();
        let cert = issue(&ca.path, &key, now - 60, now + 3600);
        std::fs::write(&cert_path, format!("{}\n", cert.to_openssh().unwrap())).unwrap();

        // El certificado no cuenta como clave, pero acompaña a la suya.
        let listed = list_in(&[dir.path().to_path_buf()]);
        assert_eq!(listed.len(), 2);
        let info = inspect(&key.path).unwrap().certificate.unwrap();
        assert_eq!(info.path, cert_path);
        assert_eq!(info.key_id, "ana@empresa");
        assert_eq!(info.serial, 7);
        assert!(!info.host);
        assert_eq!(info.principals_text(), "ana, root");
        assert_eq!(info.key_fingerprint, key.fingerprint);
        assert_eq!(info.ca_fingerprint, ca.fingerprint);
        assert_eq!(info.ca_algorithm, "ssh-ed25519");

        // Validez: desde `valid_after` (incluido) hasta `valid_before`.
        assert_eq!(info.validity(), CertValidity::Valid);
        assert_eq!(info.validity_at(now - 61), CertValidity::NotYetValid);
        assert_eq!(info.validity_at(now - 60), CertValidity::Valid);
        assert_eq!(info.validity_at(now + 3600), CertValidity::Expired);
        assert!(info.validity_text().starts_with("válido hasta el 20"));
        assert!(
            info.validity_text_at(now + 7200)
                .starts_with("caducó el 20")
        );
        assert!(info.validity_text_at(0).starts_with("no vale hasta el 20"));
        let forever = CertInfo {
            valid_after: 0,
            valid_before: u64::MAX,
            principals: vec![],
            ..info.clone()
        };
        assert_eq!(forever.validity_text(), "no caduca");
        assert_eq!(forever.principals_text(), "cualquiera");

        // Importar y borrar la clave se llevan consigo el certificado.
        let other = tempfile::tempdir().unwrap();
        let imported = import(&key.path, other.path()).unwrap();
        let copy = imported.certificate.unwrap();
        assert_eq!(copy.path, other.path().join("id-cert.pub"));
        assert_eq!(copy.key_id, info.key_id);
        delete(&imported.path).unwrap();
        assert!(!copy.path.exists());

        // Lo que no es un certificado se rechaza sin más.
        let public = dir.path().join("id.pub");
        assert!(read_cert(&public).is_err());
        std::fs::write(&cert_path, "ssh-ed25519-cert-v01@openssh.com AAAA\n").unwrap();
        assert!(read_cert(&cert_path).is_err());
        assert_eq!(inspect(&key.path).unwrap().certificate, None);
        std::fs::write(&cert_path, vec![b'A'; 100 * 1024]).unwrap();
        assert!(read_cert(&cert_path).is_err());
        assert!(read_cert(&dir.path().join("no-existe")).is_err());
    }

    /// Clave de una llave de seguridad de mentira (generada con `ssh-keygen
    /// -t ed25519-sk` y el proveedor `sk-dummy` de las pruebas de OpenSSH).
    const SK_KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAASgAAABpzay1zc2
gtZWQyNTUxOUBvcGVuc3NoLmNvbQAAACBuSsG8frqk4CcXjqW2rpECsyRNMy8M77SfBd73
LY9o/wAAAARzc2g6AAAAsFarvLdWq7y3AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY2
9tAAAAIG5Kwbx+uqTgJxeOpbaukQKzJE0zLwzvtJ8F3vctj2j/AAAABHNzaDoBAAAAQOeA
I4MWOhWKcH7VyPohMXbkwyBzxZ/Y6hsvQRF/xoBPbkrBvH66pOAnF46ltq6RArMkTTMvDO
+0nwXe9y2PaP8AAAAAAAAAEGxsYXZlIGRlIHBydWViYXMB
-----END OPENSSH PRIVATE KEY-----
";

    /// La misma clave Ed25519 en formato PuTTY, sin cifrar y cifrada con la
    /// passphrase «123» (ejemplos de prueba del propio `ssh-key`, que es
    /// quien lee este formato; `puttygen` no está en todas las máquinas).
    const PPK: &str = "PuTTY-User-Key-File-3: ssh-ed25519\n\
        Encryption: none\n\
        Comment: user@example.com\n\
        Public-Lines: 2\n\
        AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XF\n\
        Sqti\n\
        Private-Lines: 1\n\
        AAAAILYGwiLRDBba4WxwpNRRc0cuxhfgXGVpINJuVsCPtZHt\n\
        Private-MAC: \
         94140d0344fad6aa1bf7b71e9c93db11ccac8a232f8a51e11c024869d608c82d\n";
    const PPK_ENC: &str = "PuTTY-User-Key-File-3: ssh-ed25519\n\
        Encryption: aes256-cbc\n\
        Comment: user@example.com\n\
        Public-Lines: 2\n\
        AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XF\n\
        Sqti\n\
        Key-Derivation: Argon2id\n\
        Argon2-Memory: 8192\n\
        Argon2-Passes: 34\n\
        Argon2-Parallelism: 1\n\
        Argon2-Salt: 63d1d43f7bf7700720496646a2f5ec17\n\
        Private-Lines: 1\n\
        DyWtExZ3dxFutnb12tIwXBC6kWdozrvP+r6faHKBGDb4+qEar9XBiC0BmGySMHUi\n\
        Private-MAC: \
         52fd00d4ef47ebc506e4e709486c0c6bc0606e24fe2c6cb1b3d168f4da238a66\n";

    #[test]
    fn pasted_openssh_keys_are_recognised() {
        let dir = tempfile::tempdir().unwrap();
        let plain = generate(dir.path(), "id", KeyAlgorithm::Ed25519, "yo@pc", None).unwrap();
        let text = std::fs::read_to_string(&plain.path).unwrap();
        let info = inspect_text(&text).unwrap();
        assert_eq!(info.format, KeyFormat::OpenSsh);
        assert_eq!(info.algorithm, "ssh-ed25519");
        assert_eq!(info.fingerprint, plain.fingerprint);
        assert_eq!(info.comment, "yo@pc");
        assert!(!info.encrypted && !info.security_key);
        assert_eq!(info.public_openssh, plain.public_openssh);
        assert_eq!(info.describe(), "ssh-ed25519, sin passphrase (OpenSSH)");
        // Sin cifrar no hace falta passphrase, y la que sobre no molesta.
        assert!(check_passphrase(&text, "").is_ok());
        assert!(check_passphrase(&text, "la que sea").is_ok());

        // Cifrada: se sabe todo menos el secreto, y la passphrase se
        // comprueba antes de guardarla.
        let enc = generate(
            dir.path(),
            "id_enc",
            KeyAlgorithm::EcdsaP256,
            "",
            Some("frase"),
        )
        .unwrap();
        let text = std::fs::read_to_string(&enc.path).unwrap();
        let info = inspect_text(&text).unwrap();
        assert!(info.encrypted);
        assert_eq!(info.fingerprint, enc.fingerprint);
        assert_eq!(info.format, KeyFormat::OpenSsh);
        assert!(info.describe().contains("cifrada (OpenSSH)"));
        assert!(check_passphrase(&text, "frase").is_ok());
        assert!(check_passphrase(&text, "mala").is_err());
        assert!(check_passphrase(&text, "").is_err());
    }

    #[test]
    fn pasted_pem_and_putty_keys_are_recognised() {
        let dir = tempfile::tempdir().unwrap();
        let key = generate(dir.path(), "id", KeyAlgorithm::EcdsaP256, "", None).unwrap();
        let key = russh::keys::load_secret_key(&key.path, None).unwrap();

        // PEM (PKCS#8), sin cifrar y cifrada.
        let mut pem = vec![];
        russh::keys::encode_pkcs8_pem(&key, &mut pem).unwrap();
        let pem = String::from_utf8(pem).unwrap();
        let info = inspect_text(&pem).unwrap();
        assert_eq!(info.format, KeyFormat::Pem);
        assert_eq!(info.algorithm, "ecdsa-sha2-nistp256");
        assert!(!info.encrypted);
        assert_eq!(
            info.fingerprint,
            key.fingerprint(HashAlg::Sha256).to_string()
        );

        let mut enc = vec![];
        russh::keys::encode_pkcs8_pem_encrypted(&key, b"frase", 1, &mut enc).unwrap();
        let enc = String::from_utf8(enc).unwrap();
        let info = inspect_text(&enc).unwrap();
        assert_eq!(info.format, KeyFormat::Pem);
        assert!(info.encrypted);
        // Cifrada, su algoritmo no se puede saber sin la passphrase.
        assert_eq!(info.algorithm, "desconocido");
        assert!(info.fingerprint.is_empty());
        assert!(check_passphrase(&enc, "frase").is_ok());
        assert!(check_passphrase(&enc, "mala").is_err());

        // PuTTY (.ppk).
        let info = inspect_text(PPK).unwrap();
        assert_eq!(info.format, KeyFormat::Putty);
        assert_eq!(info.algorithm, "ssh-ed25519");
        assert_eq!(info.comment, "user@example.com");
        assert!(!info.encrypted);
        let info = inspect_text(PPK_ENC).unwrap();
        assert_eq!((info.format, info.encrypted), (KeyFormat::Putty, true));
        assert!(check_passphrase(PPK_ENC, "123").is_ok());
        assert!(check_passphrase(PPK_ENC, "456").is_err());
    }

    #[test]
    fn pasted_text_that_is_not_a_key_is_rejected() {
        for text in [
            "",
            "   \n\t ",
            "hola, soy un texto",
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA yo@pc",
            "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
        ] {
            assert!(inspect_text(text).is_err(), "{text:?}");
        }
        // Con las marcas correctas pero el contenido roto.
        let broken =
            "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n";
        assert!(inspect_text(broken).is_err());
        // Enorme: se rechaza por tamaño, sin intentar descifrar nada.
        let huge = format!(
            "-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n",
            "A".repeat(MAX_KEY_BYTES + 1)
        );
        let e = inspect_text(&huge).unwrap_err();
        assert!(format!("{e:#}").contains("demasiado largo"), "{e:#}");
    }

    #[test]
    fn a_pasted_security_key_is_refused() {
        let e = inspect_text(SK_KEY).unwrap_err();
        assert!(format!("{e:#}").contains("FIDO2"), "{e:#}");
    }

    #[test]
    fn security_keys_are_recognised() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("id_ed25519_sk");
        std::fs::write(&path, SK_KEY).unwrap();
        let info = inspect(&path).expect("clave de una llave de seguridad");
        assert!(info.security_key && !info.encrypted);
        assert_eq!(info.algorithm, "sk-ssh-ed25519@openssh.com");
        assert_eq!(security_key_label(&info.algorithm), Some("Ed25519"));
        assert_eq!(
            info.fingerprint,
            "SHA256:EQ0ButGpKfQtj87Zxg5CIPZ17Yqb/AVAsblpQo7Plg4"
        );
        assert_eq!(info.comment, "llave de pruebas");
        assert!(
            info.public_openssh
                .starts_with("sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29t")
        );
        // Las claves corrientes no lo son.
        let plain = generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        assert!(!plain.security_key);
        assert_eq!(security_key_label(&plain.algorithm), None);
        assert_eq!(
            security_key_label("sk-ecdsa-sha2-nistp256@openssh.com"),
            Some("ECDSA P-256")
        );
    }
}
