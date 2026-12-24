//! La felicitación de estas fiestas: qué días sale y cuál fue el último.
//! (Cómo se ve y cómo se quita está en `ui::greeting_view`.)
//!
//! Son fechas fijas, las de la versión que la trae, y no se repiten otros
//! años: Navidad hasta el 31 de diciembre de 2026 y Año Nuevo del 1 al 9 de
//! enero de 2027. Sale sola la primera vez que se abre GodRemote cada día,
//! según el reloj de este equipo. Lo último enseñado se apunta en un fichero
//! propio, que es cosa de este equipo: ni se sincroniza ni entra en las
//! copias de seguridad.

use std::path::Path;

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

/// Qué se felicita.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Greeting {
    Christmas,
    NewYear,
}

impl Greeting {
    /// La que toca un día, si está dentro de las fechas.
    pub fn on(day: NaiveDate) -> Option<Self> {
        match (day.year(), day.month(), day.day()) {
            (2026, 12, 20..) => Some(Self::Christmas),
            (2027, 1, ..=9) => Some(Self::NewYear),
            _ => None,
        }
    }
}

/// Variable de entorno con la que se cambia el día que ve la felicitación,
/// para probarla fuera de fechas: `2027-01-01`.
pub const DAY_ENV: &str = "GODREMOTE_DIA_DE_PRUEBA";

/// El día que es, según el reloj y la zona horaria de este equipo. (El de
/// [`DAY_ENV`] solo en las compilaciones de desarrollo: en las publicadas no
/// existe.)
pub fn today() -> NaiveDate {
    #[cfg(debug_assertions)]
    if let Some(day) = std::env::var(DAY_ENV)
        .ok()
        .and_then(|day| day.trim().parse().ok())
    {
        return day;
    }
    chrono::Local::now().date_naive()
}

/// Lo que se recuerda de una vez para otra (`felicitacion.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// El último día que salió sola: `2026-12-24`.
    #[serde(rename = "ultima")]
    pub last: String,
    /// Se ha pulsado «No volver a mostrar». Vale para las dos.
    #[serde(rename = "no_volver")]
    pub never: bool,
}

impl Memory {
    /// Lo guardado. Sin fichero, o con uno que no se entiende, como si no
    /// hubiera salido nunca.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        crate::paths::write_private(path, &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    /// La que tiene que salir sola ese día: una vez al día, dentro de las
    /// fechas y si no se ha dicho que no vuelva.
    pub fn due(&self, day: NaiveDate) -> Option<Greeting> {
        if self.never || self.last == day.to_string() {
            return None;
        }
        Greeting::on(day)
    }

    /// Ya ha salido ese día.
    pub fn seen(&mut self, day: NaiveDate) {
        self.last = day.to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDateTime;

    /// El día de un momento cualquiera, escrito como lo da un reloj.
    fn day(moment: &str) -> NaiveDate {
        NaiveDateTime::parse_from_str(moment, "%Y-%m-%d %H:%M:%S")
            .unwrap()
            .date()
    }

    #[test]
    fn each_greeting_has_its_dates() {
        use Greeting::{Christmas, NewYear};
        for (moment, expected) in [
            ("2026-12-19 23:59:59", None),
            ("2026-12-20 00:00:00", Some(Christmas)),
            ("2026-12-25 12:00:00", Some(Christmas)),
            ("2026-12-31 23:59:59", Some(Christmas)),
            ("2027-01-01 00:00:00", Some(NewYear)),
            ("2027-01-09 23:59:59", Some(NewYear)),
            ("2027-01-10 00:00:00", None),
            // No se repite otros años (ni salió los anteriores).
            ("2025-12-25 12:00:00", None),
            ("2026-01-01 00:00:00", None),
            ("2027-12-25 12:00:00", None),
            ("2028-01-01 00:00:00", None),
        ] {
            assert_eq!(Greeting::on(day(moment)), expected, "{moment}");
        }
    }

    #[test]
    fn it_comes_out_once_a_day() {
        let mut memory = Memory::default();
        let eve = day("2026-12-24 09:00:00");
        assert_eq!(memory.due(eve), Some(Greeting::Christmas));
        memory.seen(eve);
        assert_eq!(memory.due(day("2026-12-24 23:59:59")), None);
        assert_eq!(
            memory.due(day("2026-12-25 00:00:00")),
            Some(Greeting::Christmas)
        );
        // La de Nochevieja no tapa la de Año Nuevo.
        memory.seen(day("2026-12-31 23:59:00"));
        assert_eq!(
            memory.due(day("2027-01-01 00:00:30")),
            Some(Greeting::NewYear)
        );
    }

    #[test]
    fn never_again_is_for_both() {
        let memory = Memory {
            never: true,
            ..Default::default()
        };
        assert_eq!(memory.due(day("2026-12-26 10:00:00")), None);
        assert_eq!(memory.due(day("2027-01-02 10:00:00")), None);
    }

    #[test]
    fn it_is_remembered_in_its_own_file() {
        let dir = tempfile::tempdir().unwrap();
        // La carpeta de datos puede no existir todavía.
        let path = dir.path().join("datos").join("felicitacion.json");
        assert_eq!(Memory::load(&path), Memory::default());
        let mut memory = Memory::default();
        memory.seen(day("2026-12-24 09:00:00"));
        memory.never = true;
        memory.save(&path).unwrap();
        assert_eq!(Memory::load(&path), memory);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"ultima\": \"2026-12-24\""), "{text}");
        assert!(text.contains("\"no_volver\": true"), "{text}");
    }

    #[test]
    fn a_broken_file_does_not_matter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("felicitacion.json");
        std::fs::write(&path, b"{ esto no es").unwrap();
        assert_eq!(Memory::load(&path), Memory::default());
        // Lo que falta, por su valor de siempre; lo que no se conoce, se deja
        // pasar.
        std::fs::write(&path, br#"{"ultima": "2026-12-24", "otra": 1}"#).unwrap();
        let memory = Memory::load(&path);
        assert_eq!(memory.last, "2026-12-24");
        assert!(!memory.never);
    }
}
