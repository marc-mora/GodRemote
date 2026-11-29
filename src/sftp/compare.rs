//! Comparar dos carpetas sin tocar nada: lo que solo está en un lado, lo
//! que es distinto y lo que es igual.
//!
//! Se recorren igual que para sincronizar ([`super::SftpCmd::SyncScan`]) y
//! se clasifican con el mismo cálculo ([`super::plan_sync`]): tamaño y fecha,
//! con su tolerancia, y sin pasar por enlaces. Si se pide, el contenido se
//! compara además con una suma SHA-256: aquí leyendo los ficheros y en el
//! servidor con `sha256sum`, por un canal de ejecución de la misma conexión
//! SSH. Solo se calcula de los ficheros que están en los dos lados con el
//! mismo tamaño (con distinto tamaño ya se sabe que difieren), con un tope de
//! ficheros y de bytes, y se puede cancelar.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Result, bail};
use russh::ChannelMsg;
use sha2::{Digest, Sha256};

use super::{SyncFile, SyncMode, SyncScan, SyncState, Transfer, plan_sync};
use crate::i18n::tr;
use crate::ssh::SshHandle;
use crate::trf;

/// Ficheros de los que se calcula la suma en una comparación.
pub const MAX_HASH_FILES: usize = 5_000;
/// Bytes que se leen como mucho en cada lado para calcular las sumas.
pub const MAX_HASH_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// Lo que se sabe del contenido de un fichero que está en los dos lados.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// No se ha mirado (o no hacía falta: el tamaño ya es distinto).
    NotChecked,
    Same,
    Different,
    /// No se ha podido saber, con el motivo.
    Unknown(String),
}

/// Grupos en que se enseña una comparación (y por los que se filtra).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    OnlyLocal,
    OnlyRemote,
    Different,
    Equal,
    /// Enlaces, ficheros especiales y lo que es fichero en un lado y carpeta
    /// en el otro: no se comparan.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareItem {
    /// Ruta relativa a las dos carpetas.
    pub path: String,
    pub is_dir: bool,
    /// Lo que dice el cálculo de la sincronización (tamaño y fecha).
    pub state: SyncState,
    pub local: Option<SyncFile>,
    pub remote: Option<SyncFile>,
    pub content: Content,
}

impl CompareItem {
    pub fn category(&self) -> Category {
        match (self.state, &self.content) {
            (SyncState::OnlyLocal, _) => Category::OnlyLocal,
            (SyncState::OnlyRemote, _) => Category::OnlyRemote,
            (SyncState::TypeConflict | SyncState::Ignored, _) => Category::Other,
            // El contenido, si se ha mirado, manda sobre las fechas.
            (_, Content::Same) => Category::Equal,
            (_, Content::Different) => Category::Different,
            (SyncState::Equal, _) => Category::Equal,
            _ => Category::Different,
        }
    }

    /// Está en los dos lados con el mismo tamaño: solo la suma dirá si el
    /// contenido es el mismo.
    fn needs_hash(&self) -> bool {
        !self.is_dir
            && !matches!(self.state, SyncState::TypeConflict | SyncState::Ignored)
            && matches!((self.local, self.remote), (Some(l), Some(r)) if l.size == r.size)
    }
}

/// Clasifica lo que hay en las dos carpetas.
pub fn compare(scan: &SyncScan) -> Vec<CompareItem> {
    // El plan de los dos sentidos enseña cada fichero y cada carpeta que
    // está en un solo lado; de lo que se haría con ellos no se hace caso.
    plan_sync(scan, SyncMode::Both, false)
        .into_iter()
        .map(|item| CompareItem {
            local: scan.local.files.get(&item.path).copied(),
            remote: scan.remote.files.get(&item.path).copied(),
            path: item.path,
            is_dir: item.is_dir,
            state: item.state,
            content: Content::NotChecked,
        })
        .collect()
}

/// Ficheros de los que hay que calcular la suma para comparar su
/// contenido, con su tamaño, dentro de los topes; y cuántos se quedan fuera
/// por ellos.
pub fn hash_candidates(items: &[CompareItem]) -> (Vec<(String, u64)>, usize) {
    let mut chosen = vec![];
    let (mut bytes, mut left_out) = (0u64, 0);
    for item in items
        .iter()
        .filter(|i| i.needs_hash() && i.content == Content::NotChecked)
    {
        let size = item.local.map_or(0, |f| f.size);
        if chosen.len() >= MAX_HASH_FILES || bytes.saturating_add(size) > MAX_HASH_BYTES {
            left_out += 1;
            continue;
        }
        bytes += size;
        chosen.push((item.path.clone(), size));
    }
    (chosen, left_out)
}

/// Sumas calculadas: por ruta relativa, la suma (en hexadecimal) o por qué
/// no se ha podido calcular.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checksums {
    pub local: BTreeMap<String, Result<String, String>>,
    pub remote: BTreeMap<String, Result<String, String>>,
    /// Por qué no se ha podido calcular nada en el servidor (no tiene
    /// `sha256sum`, no deja ejecutar órdenes…).
    pub remote_unavailable: Option<String>,
}

/// Anota en la comparación lo que dicen las sumas.
pub fn apply_checksums(items: &mut [CompareItem], sums: &Checksums) {
    for item in items.iter_mut().filter(|i| i.needs_hash()) {
        let (Some(local), remote) = (sums.local.get(&item.path), sums.remote.get(&item.path))
        else {
            continue;
        };
        item.content = match (local, remote, &sums.remote_unavailable) {
            (Ok(l), Some(Ok(r)), _) if l == r => Content::Same,
            (Ok(_), Some(Ok(_)), _) => Content::Different,
            (Err(e), _, _) | (_, Some(Err(e)), _) => Content::Unknown(e.clone()),
            (_, None, Some(why)) => Content::Unknown(why.clone()),
            (_, None, None) => Content::Unknown(tr("no se pudo leer en el servidor").into()),
        };
    }
}

// --- Cálculo de las sumas -----------------------------------------------

/// Calcula las sumas de `files` en las dos carpetas a la vez.
pub(super) async fn checksums(
    handle: &SshHandle,
    local: &Path,
    remote: &str,
    files: &[(String, u64)],
    t: &Arc<Transfer>,
) -> Result<Checksums> {
    // Cada fichero se lee en los dos lados.
    t.add_total(files.iter().map(|(_, size)| size * 2).sum());
    let local_sums = {
        let (root, files, t) = (local.to_path_buf(), files.to_vec(), t.clone());
        tokio::task::spawn_blocking(move || local_checksums(&root, &files, &t))
    };
    let (local_sums, remote_sums) =
        tokio::join!(local_sums, remote_checksums(handle, remote, files, t));
    t.check()?;
    let local = local_sums??;
    let (remote, remote_unavailable) = match remote_sums? {
        Ok(sums) => (sums, None),
        Err(why) => (BTreeMap::new(), Some(why)),
    };
    Ok(Checksums {
        local,
        remote,
        remote_unavailable,
    })
}

/// Ruta local de un fichero relativo a la carpeta comparada.
fn local_path(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, c| p.join(c))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn local_checksums(
    root: &Path,
    files: &[(String, u64)],
    t: &Transfer,
) -> Result<BTreeMap<String, Result<String, String>>> {
    let mut sums = BTreeMap::new();
    let mut buf = vec![0u8; 1024 * 1024];
    for (rel, size) in files {
        t.check()?;
        let path = local_path(root, rel);
        let mut read = 0u64;
        let sum = (|| -> std::io::Result<String> {
            // Lo que entretanto se haya vuelto un enlace no se sigue.
            if !std::fs::symlink_metadata(&path)?.is_file() {
                return Err(std::io::Error::other(tr("ya no es un fichero normal")));
            }
            let mut file = std::fs::File::open(&path)?;
            let mut hasher = Sha256::new();
            loop {
                if t.cancel.load(Ordering::Relaxed) {
                    return Err(std::io::Error::other(tr("Cancelado")));
                }
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                read += n as u64;
                t.progress(n as u64, rel, false);
            }
            Ok(hex(&hasher.finalize()))
        })();
        // Lo que no se llegó a leer cuenta igual para el progreso.
        t.progress(size.saturating_sub(read), rel, false);
        sums.insert(rel.clone(), sum.map_err(|e| e.to_string()));
    }
    t.check()?;
    Ok(sums)
}

/// Un texto entre comillas simples para la shell del servidor (vale para
/// sh, bash, zsh y fish).
pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Salida de una orden, acotada.
struct Output {
    status: Option<u32>,
    stdout: Vec<u8>,
}

/// Lo más que se lee de la salida de una orden.
const MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Ejecuta una orden en el servidor y recoge su salida (acotada). Se puede
/// cancelar mientras espera.
async fn exec(handle: &SshHandle, command: &str, t: &Transfer) -> Result<Output> {
    let mut channel = handle.channel_open_session().await?;
    channel.exec(true, command.as_bytes()).await?;
    // Sin nada que leer: si en lugar de la orden el servidor arranca otra
    // cosa (un `ForceCommand`), termina en vez de quedarse esperando.
    let _ = channel.eof().await;
    let mut out = Output {
        status: None,
        stdout: vec![],
    };
    let mut accepted = false;
    loop {
        let msg = tokio::select! {
            msg = channel.wait() => msg,
            _ = t.cancelled() => {
                let _ = channel.close().await;
                bail!("{}", tr("Cancelado"));
            }
        };
        match msg {
            Some(ChannelMsg::Success) => accepted = true,
            Some(ChannelMsg::Failure) if !accepted => {
                bail!("{}", tr("el servidor no aceptó ejecutar la orden"))
            }
            Some(ChannelMsg::Data { data }) => {
                if out.stdout.len() + data.len() > MAX_OUTPUT {
                    let _ = channel.close().await;
                    bail!("{}", tr("la orden del servidor ha escrito demasiado"));
                }
                out.stdout.extend_from_slice(&data);
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => out.status = Some(exit_status),
            Some(ChannelMsg::Close) | None => break,
            Some(_) => {}
        }
    }
    Ok(out)
}

/// Cómo escribe sus resultados el `sha256sum` del servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    /// `-z` (GNU coreutils): cada resultado acaba en un byte nulo y los
    /// nombres van tal cual.
    Zero,
    /// Uno por línea; GNU escapa los nombres con `\` o saltos de línea.
    Lines,
}

/// Interpreta la salida de `sha256sum`: suma por nombre.
fn parse_sums(output: &[u8], format: Format) -> BTreeMap<String, String> {
    let mut sums = BTreeMap::new();
    let separator = match format {
        Format::Zero => b'\0',
        Format::Lines => b'\n',
    };
    for record in output.split(|b| *b == separator) {
        let Ok(record) = std::str::from_utf8(record) else {
            continue;
        };
        // Con un nombre escapado, GNU pone una barra invertida delante.
        let (escaped, record) = match (format, record.strip_prefix('\\')) {
            (Format::Lines, Some(rest)) => (true, rest),
            _ => (false, record),
        };
        // «<64 cifras> <espacio o *><nombre>».
        let (Some(sum), Some(rest)) = (record.get(..64), record.get(64..)) else {
            continue;
        };
        if !sum.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let Some(name) = rest
            .strip_prefix(" ")
            .and_then(|r| r.get(1..))
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let name = if escaped {
            unescape(name)
        } else {
            name.to_string()
        };
        sums.insert(name, sum.to_ascii_lowercase());
    }
    sums
}

/// Deshace el escapado de GNU: `\\` y `\n`.
fn unescape(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut chars = name.chars();
    while let Some(c) = chars.next() {
        match (c, chars.clone().next()) {
            ('\\', Some('\\')) => {
                out.push('\\');
                chars.next();
            }
            ('\\', Some('n')) => {
                out.push('\n');
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

/// Tandas de ficheros para no pasar de una línea de órdenes razonable.
fn batches(files: &[(String, u64)]) -> Vec<&[(String, u64)]> {
    const MAX_ARGS: usize = 200;
    const MAX_BYTES: usize = 32 * 1024;
    let mut out = vec![];
    let (mut start, mut bytes) = (0, 0);
    for (i, (rel, _)) in files.iter().enumerate() {
        let len = rel.len() + 4;
        if i > start && (i - start >= MAX_ARGS || bytes + len > MAX_BYTES) {
            out.push(&files[start..i]);
            start = i;
            bytes = 0;
        }
        bytes += len;
    }
    if start < files.len() {
        out.push(&files[start..]);
    }
    out
}

/// Sumas en el servidor. `Ok(Err(motivo))` si allí no se pueden calcular.
async fn remote_checksums(
    handle: &SshHandle,
    root: &str,
    files: &[(String, u64)],
    t: &Transfer,
) -> Result<Result<BTreeMap<String, Result<String, String>>, String>> {
    let unavailable = || {
        tr("el servidor no tiene sha256sum o no deja ejecutar órdenes: se compara solo por tamaño y fecha")
            .to_string()
    };
    if files.is_empty() {
        return Ok(Ok(BTreeMap::new()));
    }
    let probe = match exec(handle, "command -v sha256sum", t).await {
        Ok(probe) => probe,
        Err(e) => {
            t.check()?;
            return Ok(Err(trf!(
                "{why} ({error})",
                why = unavailable(),
                error = format!("{e:#}")
            )));
        }
    };
    if probe.status != Some(0) || probe.stdout.is_empty() {
        return Ok(Err(unavailable()));
    }
    let mut format = Format::Zero;
    let mut sums = BTreeMap::new();
    for batch in batches(files) {
        t.check()?;
        let mut found = BTreeMap::new();
        for attempt in [Format::Zero, Format::Lines] {
            if attempt == Format::Zero && format == Format::Lines {
                continue;
            }
            // Uno por línea no deja distinguir nombres con saltos de línea
            // en todos los `sha256sum`: esos se quedan sin comprobar.
            let names: Vec<&str> = batch
                .iter()
                .map(|(rel, _)| rel.as_str())
                .filter(|rel| attempt == Format::Zero || !rel.contains(['\n', '\\']))
                .collect();
            if names.is_empty() {
                break;
            }
            let flag = if attempt == Format::Zero { " -z" } else { "" };
            let args: Vec<String> = names.iter().map(|n| shell_quote(n)).collect();
            let command = format!(
                "cd -- {} && sha256sum{flag} -- {}",
                shell_quote(root),
                args.join(" ")
            );
            let output = exec(handle, &command, t).await?;
            found = parse_sums(&output.stdout, attempt);
            // Un `sha256sum` sin `-z` (el de busybox) no escribe nada: se
            // prueba sin él y, si así sí, se sigue así. (Si no sale nada de
            // ninguna forma, es que no se pudo leer ninguno de la tanda.)
            if !found.is_empty() {
                format = attempt;
                break;
            }
        }
        for (rel, size) in batch {
            let sum = found
                .remove(rel)
                .ok_or_else(|| tr("no se pudo leer en el servidor").to_string());
            sums.insert(rel.clone(), sum);
            t.progress(*size, rel, false);
        }
    }
    Ok(Ok(sums))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sftp::SyncTree;

    fn tree(files: &[(&str, u64, i64)], dirs: &[&str], ignored: &[&str]) -> SyncTree {
        SyncTree {
            files: files
                .iter()
                .map(|&(p, size, mtime)| {
                    let file = SyncFile {
                        size,
                        mtime: Some(mtime),
                    };
                    (p.to_string(), file)
                })
                .collect(),
            dirs: dirs.iter().map(|d| d.to_string()).collect(),
            ignored: ignored.iter().map(|d| d.to_string()).collect(),
        }
    }

    fn sample() -> SyncScan {
        SyncScan {
            local: tree(
                &[
                    ("igual.txt", 5, 100),
                    ("solo-local.txt", 3, 100),
                    ("tamano.txt", 4, 100),
                    ("fecha.txt", 6, 500),
                    ("mismo.txt", 8, 100),
                    ("sub/dentro.txt", 1, 100),
                ],
                &["sub", "vacia"],
                &["enlace"],
            ),
            remote: tree(
                &[
                    ("igual.txt", 5, 101),
                    ("solo-remoto.txt", 3, 100),
                    ("tamano.txt", 9, 100),
                    ("fecha.txt", 6, 100),
                    ("mismo.txt", 8, 100),
                ],
                &["otra"],
                &[],
            ),
        }
    }

    fn category(items: &[CompareItem], path: &str) -> Category {
        items.iter().find(|i| i.path == path).unwrap().category()
    }

    #[test]
    fn classification_reuses_the_sync_plan() {
        use Category::*;
        let items = compare(&sample());
        assert_eq!(category(&items, "igual.txt"), Equal);
        assert_eq!(category(&items, "solo-local.txt"), OnlyLocal);
        assert_eq!(category(&items, "sub/dentro.txt"), OnlyLocal);
        assert_eq!(category(&items, "sub"), OnlyLocal);
        assert_eq!(category(&items, "vacia"), OnlyLocal);
        assert_eq!(category(&items, "solo-remoto.txt"), OnlyRemote);
        assert_eq!(category(&items, "otra"), OnlyRemote);
        assert_eq!(category(&items, "tamano.txt"), Different);
        assert_eq!(category(&items, "fecha.txt"), Different);
        assert_eq!(category(&items, "enlace"), Other);
        let fecha = items.iter().find(|i| i.path == "fecha.txt").unwrap();
        assert_eq!(fecha.state, SyncState::LocalNewer);
        assert_eq!(
            (fecha.local.unwrap().mtime, fecha.remote.unwrap().mtime),
            (Some(500), Some(100))
        );
        // Lo mismo que el plan, ni más ni menos.
        let plan = plan_sync(&sample(), SyncMode::Both, false);
        assert_eq!(items.len(), plan.len());
    }

    #[test]
    fn content_checks_refine_the_comparison() {
        let mut items = compare(&sample());
        // Solo los que tienen el mismo tamaño en los dos lados.
        let (files, left_out) = hash_candidates(&items);
        let names: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(names, ["fecha.txt", "igual.txt", "mismo.txt"]);
        assert_eq!(left_out, 0);

        let ok = |s: &str| Ok(s.to_string());
        let sums = Checksums {
            local: BTreeMap::from([
                ("fecha.txt".to_string(), ok("aa")),
                ("igual.txt".to_string(), ok("bb")),
                ("mismo.txt".to_string(), ok("cc")),
            ]),
            remote: BTreeMap::from([
                ("fecha.txt".to_string(), ok("aa")),
                ("igual.txt".to_string(), ok("b2")),
                ("mismo.txt".to_string(), Err("permiso denegado".to_string())),
            ]),
            remote_unavailable: None,
        };
        apply_checksums(&mut items, &sums);
        let get = |p: &str| items.iter().find(|i| i.path == p).unwrap().clone();
        // Distinta fecha y mismo contenido: igual.
        assert_eq!(get("fecha.txt").content, Content::Same);
        assert_eq!(get("fecha.txt").category(), Category::Equal);
        // Mismo tamaño y fecha, pero otro contenido: distinto.
        assert_eq!(get("igual.txt").content, Content::Different);
        assert_eq!(get("igual.txt").category(), Category::Different);
        assert_eq!(
            get("mismo.txt").content,
            Content::Unknown("permiso denegado".into())
        );
        assert_eq!(get("mismo.txt").category(), Category::Equal);
        // Los ya comprobados (también el que no se pudo) no se vuelven a pedir.
        assert!(hash_candidates(&items).0.is_empty());

        // Sin `sha256sum` en el servidor se dice por qué.
        let mut items = compare(&sample());
        let sums = Checksums {
            local: sums.local.clone(),
            remote: BTreeMap::new(),
            remote_unavailable: Some("sin sha256sum".into()),
        };
        apply_checksums(&mut items, &sums);
        let fecha = items.iter().find(|i| i.path == "fecha.txt").unwrap();
        assert_eq!(fecha.content, Content::Unknown("sin sha256sum".into()));
        assert_eq!(fecha.category(), Category::Different);
    }

    #[test]
    fn content_checks_are_bounded() {
        let many: Vec<(String, u64, i64)> = (0..MAX_HASH_FILES + 7)
            .map(|i| (format!("f{i:05}"), 10, 100))
            .collect();
        let files: Vec<(&str, u64, i64)> =
            many.iter().map(|(p, s, m)| (p.as_str(), *s, *m)).collect();
        let side = tree(&files, &[], &[]);
        let scan = SyncScan {
            local: side.clone(),
            remote: side,
        };
        let (chosen, left_out) = hash_candidates(&compare(&scan));
        assert_eq!((chosen.len(), left_out), (MAX_HASH_FILES, 7));

        let big = tree(
            &[("a", MAX_HASH_BYTES - 5, 1), ("b", 10, 1), ("c", 5, 1)],
            &[],
            &[],
        );
        let scan = SyncScan {
            local: big.clone(),
            remote: big,
        };
        let (chosen, left_out) = hash_candidates(&compare(&scan));
        let names: Vec<&str> = chosen.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!((names, left_out), (vec!["a", "c"], 1));
    }

    #[test]
    fn sha256sum_output_is_parsed_in_both_formats() {
        let sum = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let other = "9F86D081884C7D659A2FEAA0C55AD015A3BF4F1B2B0B822CD15D6C15B0F00A08";
        let zero = format!("{sum}  con espacios.txt\0{other} *binario\0{sum}  salto\nde línea\0");
        let parsed = parse_sums(zero.as_bytes(), Format::Zero);
        assert_eq!(parsed["con espacios.txt"], sum);
        assert_eq!(parsed["binario"], other.to_ascii_lowercase());
        assert_eq!(parsed["salto\nde línea"], sum);
        assert_eq!(parsed.len(), 3);

        let lines = format!("{sum}  ñandú.txt\n\\{sum}  barra\\\\invertida\nbasura\n{sum}  \n");
        let parsed = parse_sums(lines.as_bytes(), Format::Lines);
        assert_eq!(parsed["ñandú.txt"], sum);
        assert_eq!(parsed["barra\\invertida"], sum);
        assert!(!parsed.contains_key("basura"));
        assert_eq!(unescape("a\\nb\\\\c\\x"), "a\nb\\c\\x");
    }

    #[test]
    fn quoting_and_batches() {
        assert_eq!(shell_quote("normal"), "'normal'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote("$(rm -rf ~) `x`"), "'$(rm -rf ~) `x`'");
        let files: Vec<(String, u64)> = (0..450).map(|i| (format!("f{i}"), 1)).collect();
        let sizes: Vec<usize> = batches(&files).iter().map(|b| b.len()).collect();
        assert_eq!(sizes, [200, 200, 50]);
        let long: Vec<(String, u64)> = (0..10)
            .map(|i| (format!("{i}{}", "x".repeat(10_000)), 1))
            .collect();
        assert!(batches(&long).iter().all(|b| b.len() <= 3));
        assert_eq!(batches(&long).iter().map(|b| b.len()).sum::<usize>(), 10);
        assert!(batches(&[]).is_empty());
    }
}
