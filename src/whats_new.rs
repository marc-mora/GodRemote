//! Las novedades de cada versión, contadas a quien usa GodRemote: el texto
//! que lleva el ejecutable y cuáles se han visto ya. La pestaña que las
//! enseña es `ui::whats_new_view`.
//!
//! # El texto
//!
//! Un fichero por versión e idioma, `docs/novedades/<versión>.<es|en>.md`. Al
//! publicar una versión se escriben los dos y se da de alta en [`RELEASES`]:
//! una prueba falla si falta la de `Cargo.toml`. Cómo se escriben está en
//! `whats_new/notes.rs`. (Las notas de `docs/versiones/` son otra cosa: las
//! de la página de descargas de GitHub.)
//!
//! # Cuándo salen solas
//!
//! La primera vez que se abre cada versión. `novedades.json` guarda la más
//! alta cuyas novedades se han visto:
//!
//! - si es menor que esta, salen todas las que falten;
//! - si es esta o una mayor (se ha abierto una copia vieja), nada;
//! - si no está, pero hay datos de GodRemote, se viene de la 0.15 o de una
//!   anterior, que no lo escribían: salen las de esta versión;
//! - si no está y tampoco hay datos, GodRemote es nuevo aquí. Se apunta y no
//!   sale nada: para quien empieza, todo es nuevo.
//!
//! No va en `settings.json` porque ese fichero se sincroniza entre equipos y
//! entra en la copia de seguridad, y porque una versión vieja, al guardarlo,
//! pierde las claves que no conoce.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::Lang;
use crate::update_check::{PROJECT_URL, is_newer, parse_version};

mod notes;
#[cfg(test)]
mod tests;

pub use notes::{Block, Group, Improvement, Notes, Span, Style};

/// La versión en marcha.
const RUNNING: &str = env!("CARGO_PKG_VERSION");

/// Las novedades de una versión, tal como están escritas.
#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    pub version: &'static str,
    pub es: &'static str,
    pub en: &'static str,
}

impl Release {
    /// El texto en un idioma. Sin `full`, sin lo que solo lleva la edición
    /// completa.
    pub fn notes(&self, lang: Lang, full: bool) -> Notes {
        let text = match lang {
            Lang::Es => self.es,
            Lang::En => self.en,
        };
        notes::parse(text, full)
    }

    /// Su página, con la lista entera de cambios y las descargas.
    pub fn url(&self) -> String {
        format!("{PROJECT_URL}/releases/tag/v{}", self.version)
    }
}

/// Una versión, con sus dos ficheros de `docs/novedades/`.
macro_rules! release {
    ($version:literal) => {
        Release {
            version: $version,
            es: include_str!(concat!("../docs/novedades/", $version, ".es.md")),
            en: include_str!(concat!("../docs/novedades/", $version, ".en.md")),
        }
    };
}

/// Las que lleva el ejecutable, de la más nueva a la más vieja.
pub static RELEASES: &[Release] = &[release!("0.16.0")];

/// Lo que guarda `novedades.json`.
#[derive(Debug, Serialize, Deserialize)]
struct Seen {
    /// La versión más alta cuyas novedades se han visto.
    #[serde(rename = "vista")]
    version: String,
}

/// Lo que deja en su carpeta quien ya ha usado GodRemote.
const TRACES: [&str; 4] = ["sessions.json", "settings.json", "vault.json", "state.json"];

fn file(dir: &Path) -> PathBuf {
    dir.join("novedades.json")
}

/// La versión apuntada en `dir`; `None` si no hay o no se entiende.
fn seen(dir: &Path) -> Option<String> {
    let data = std::fs::read(file(dir)).ok()?;
    let seen: Seen = serde_json::from_slice(&data).ok()?;
    parse_version(&seen.version).map(|_| seen.version)
}

/// Lo que hay que enseñar al arrancar, de la más nueva a la más vieja. Se
/// pregunta antes de que GodRemote escriba nada en `dir`, su carpeta de
/// datos: después ya no se distinguiría una instalación nueva.
pub fn at_startup(dir: &Path) -> Vec<&'static Release> {
    let seen = seen(dir);
    // (Si `novedades.json` está pero roto, también se ha usado.)
    let used = file(dir).exists() || TRACES.iter().any(|name| dir.join(name).exists());
    if seen.is_none() && !used {
        // Si no se puede escribir ahí, tampoco se podrá luego: no sale nada.
        let _ = mark_seen(dir);
        return vec![];
    }
    missing(RELEASES, RUNNING, seen.as_deref())
}

/// Las de `releases` que le faltan por ver a quien ya usaba GodRemote y
/// ahora abre la `running`. `seen` es la última que vio, si se sabe.
fn missing<'a>(releases: &'a [Release], running: &str, seen: Option<&str>) -> Vec<&'a Release> {
    let mut known = releases
        .iter()
        .filter(|release| !is_newer(release.version, running));
    match seen {
        Some(seen) => known
            .filter(|release| is_newer(release.version, seen))
            .collect(),
        None => known.next().into_iter().collect(),
    }
}

/// Apunta en `dir` que se han visto las de esta versión. Nunca baja: si se
/// abre una copia vieja, lo que ya se vio con la nueva sigue visto.
pub fn mark_seen(dir: &Path) -> std::io::Result<()> {
    mark_seen_as(dir, RUNNING)
}

fn mark_seen_as(dir: &Path, version: &str) -> std::io::Result<()> {
    if seen(dir).is_some_and(|seen| !is_newer(version, &seen)) {
        return Ok(());
    }
    let seen = Seen {
        version: version.to_string(),
    };
    crate::paths::write_private(&file(dir), &serde_json::to_vec_pretty(&seen)?)
}
