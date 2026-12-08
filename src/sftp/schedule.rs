//! Copias programadas de carpetas: «cópiame cada noche esta carpeta del
//! servidor a mi equipo».
//!
//! Aquí está qué es una tarea, cómo se guarda y cuándo le toca; ejecutarla
//! es cosa de `ui::copy_tasks_view`, que usa la conexión de siempre
//! ([`super::spawn`]) y el plan de sincronización que ya hay
//! ([`super::plan_sync`]), no otra copia.
//!
//! Se guardan con los ajustes de esta máquina (`copias_programadas` de
//! `settings.json`) y **no se sincronizan** entre los equipos del usuario:
//! la mitad de cada tarea es una ruta de esta máquina, que en otra no
//! existiría o sería otra cosa.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use crate::i18n::tr;
use crate::sftp::SyncMode;
use crate::{mark, trf};

/// Minutos entre pasadas: lo mínimo, lo de fábrica y lo máximo.
pub const MIN_EVERY: u32 = 5;
pub const DEFAULT_EVERY: u32 = 24 * 60;
pub const MAX_EVERY: u32 = 90 * 24 * 60;
/// Tareas que se guardan, como mucho.
pub const MAX_TASKS: usize = 50;
pub const MAX_NAME: usize = 40;
pub const MAX_PATH: usize = 1024;
/// Lo que se guarda del motivo de la última pasada.
pub const MAX_DETAIL: usize = 300;

/// Hacia dónde va la copia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Direction {
    /// Del servidor a este equipo (lo normal en una copia de seguridad).
    #[default]
    #[serde(rename = "del_servidor")]
    Download,
    /// De este equipo al servidor.
    #[serde(rename = "al_servidor")]
    Upload,
    /// En los dos sentidos: gana el más reciente.
    #[serde(rename = "los_dos")]
    Both,
}

impl Direction {
    pub const ALL: [Direction; 3] = [Direction::Download, Direction::Upload, Direction::Both];

    /// Cómo se le nombra al usuario (se traduce al pintar).
    pub fn label(self) -> &'static str {
        match self {
            Direction::Download => mark!("del servidor a este equipo"),
            Direction::Upload => mark!("de este equipo al servidor"),
            Direction::Both => mark!("en los dos sentidos (gana el más reciente)"),
        }
    }

    pub fn mode(self) -> SyncMode {
        match self {
            Direction::Download => SyncMode::Download,
            Direction::Upload => SyncMode::Upload,
            Direction::Both => SyncMode::Both,
        }
    }

    /// En los dos sentidos no sobra nada: no se puede borrar.
    pub fn can_delete(self) -> bool {
        self != Direction::Both
    }
}

/// Cómo acabó una pasada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    #[serde(rename = "bien")]
    pub ok: bool,
    /// En una frase: lo que se copió, o por qué no.
    #[serde(rename = "detalle")]
    pub detail: String,
}

/// Una copia programada, como la define el usuario y como se guarda.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyTask {
    pub id: Uuid,
    #[serde(rename = "nombre")]
    pub name: String,
    /// Equipo del árbol del que (o al que) se copia.
    #[serde(rename = "equipo")]
    pub host: Option<Uuid>,
    /// Carpeta del servidor.
    #[serde(rename = "carpeta_servidor")]
    pub remote: String,
    /// Carpeta de esta máquina.
    #[serde(rename = "carpeta_local")]
    pub local: String,
    #[serde(rename = "sentido")]
    pub direction: Direction,
    /// Borrar en el destino lo que ya no está en el origen.
    #[serde(rename = "borrar_lo_que_sobra")]
    pub delete: bool,
    /// Minutos entre pasadas.
    #[serde(rename = "cada_minutos")]
    pub every: u32,
    #[serde(rename = "activa")]
    pub enabled: bool,
    /// Cuándo terminó la última pasada (segundos Unix).
    #[serde(rename = "ultima")]
    pub last: Option<i64>,
    #[serde(rename = "ultimo_resultado")]
    pub last_result: Option<Outcome>,
}

impl Default for CopyTask {
    fn default() -> Self {
        Self {
            id: Uuid::nil(),
            name: String::new(),
            host: None,
            remote: String::new(),
            local: String::new(),
            direction: Direction::default(),
            delete: false,
            every: DEFAULT_EVERY,
            enabled: true,
            last: None,
            last_result: None,
        }
    }
}

/// Deja un texto en una sola línea, sin caracteres de control y con un
/// largo máximo.
fn single_line(text: &str, max: usize) -> String {
    text.trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

impl CopyTask {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            ..Default::default()
        }
    }

    /// Deja cada valor dentro de sus límites.
    pub fn sanitize(&mut self) {
        if self.id.is_nil() {
            self.id = Uuid::new_v4();
        }
        self.name = single_line(&self.name, MAX_NAME);
        self.remote = single_line(&self.remote, MAX_PATH);
        self.local = single_line(&self.local, MAX_PATH);
        self.every = self.every.clamp(MIN_EVERY, MAX_EVERY);
        self.delete &= self.direction.can_delete();
        if self.name.is_empty() {
            self.name = single_line(&self.remote, MAX_NAME);
        }
        if let Some(outcome) = &mut self.last_result {
            outcome.detail = single_line(&outcome.detail, MAX_DETAIL);
        }
    }

    /// Se puede guardar: tiene equipo y las dos carpetas.
    pub fn problem(&self) -> Option<&'static str> {
        if self.host.is_none() {
            Some(mark!("Falta el equipo"))
        } else if self.remote.trim().is_empty() {
            Some(mark!("Falta la carpeta del servidor"))
        } else if self.local.trim().is_empty() {
            Some(mark!("Falta la carpeta de este equipo"))
        } else {
            None
        }
    }

    /// Cuándo le toca la siguiente pasada (segundos Unix); `None` si está
    /// desactivada o no se puede ejecutar.
    pub fn next_run(&self) -> Option<i64> {
        if !self.enabled || self.problem().is_some() {
            return None;
        }
        Some(match self.last {
            // Nunca se ha ejecutado: le toca ya.
            None => 0,
            Some(last) => last.saturating_add(i64::from(self.every) * 60),
        })
    }

    /// Le toca ahora.
    pub fn due(&self, now: i64) -> bool {
        self.next_run().is_some_and(|next| now >= next)
    }

    /// «cada 30 min», «cada 12 h», «cada 2 días».
    pub fn every_label(&self) -> String {
        every_label(self.every)
    }
}

/// «cada 30 min», «cada 12 h», «cada 2 días».
pub fn every_label(minutes: u32) -> String {
    if minutes.is_multiple_of(24 * 60) {
        let days = minutes / (24 * 60);
        if days == 1 {
            return tr("cada día").to_string();
        }
        return trf!("cada {n} días", n = days);
    }
    if minutes.is_multiple_of(60) {
        return trf!("cada {n} h", n = minutes / 60);
    }
    trf!("cada {n} min", n = minutes)
}

/// Sanea la lista: cada tarea dentro de sus límites, sin las que no se
/// pueden ejecutar, sin identificadores repetidos y sin pasar del tope.
pub fn sanitize(tasks: &mut Vec<CopyTask>) {
    let mut seen = BTreeSet::new();
    tasks.retain_mut(|task| {
        task.sanitize();
        task.problem().is_none() && seen.insert(task.id)
    });
    tasks.truncate(MAX_TASKS);
}

/// Lee la lista guardada sin que una tarea ilegible (de otra versión, o
/// estropeada a mano) deje sin leer el resto de los ajustes: la que no se
/// entiende se descarta.
pub fn lenient<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<CopyTask>, D::Error> {
    let serde_json::Value::Array(items) = serde_json::Value::deserialize(d)? else {
        return Ok(vec![]);
    };
    Ok(items
        .into_iter()
        .filter_map(|item| serde_json::from_value(item).ok())
        .collect())
}

/// Las tareas a las que les toca y no se están ejecutando ya: nunca se
/// solapan dos pasadas de la misma.
pub fn due_now(tasks: &[CopyTask], running: &BTreeSet<Uuid>, now: i64) -> Vec<Uuid> {
    tasks
        .iter()
        .filter(|task| task.due(now) && !running.contains(&task.id))
        .map(|task| task.id)
        .collect()
}

#[cfg(test)]
mod tests;
