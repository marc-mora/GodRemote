//! Cuándo se bloquea solo el baúl: tras unos minutos sin actividad o solo
//! al cerrar GodRemote (⚙ Ajustes → Protecciones).
//!
//! Se guarda en el ajuste de siempre, `bloqueo_baul`: los minutos, y 0 para
//! «solo al cerrar» (lo que antes era la casilla desmarcada), así que los
//! ajustes de antes se leen igual y una versión anterior entiende los de
//! ahora. Con «solo al cerrar» nada más lo bloquea solo: ni el bloqueo de
//! Bitwarden ni el olvido de las bases de KeePass, que siguen al baúl y usan
//! los mismos minutos; GodRemote no mira la suspensión del equipo ni el
//! bloqueo de la pantalla. Siempre se puede bloquear a mano (🔐 Baúl ➡
//! Bloquear, o la paleta de órdenes).

use crate::i18n::tr;
use crate::ui::number::Number;

/// Minutos de fábrica del bloqueo por inactividad.
pub const DEFAULT_MINUTES: u32 = 15;

/// Cuándo se bloquea solo el baúl, según el ajuste guardado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockMode {
    /// Tras estos minutos sin teclado ni ratón en GodRemote.
    Idle(u32),
    /// Solo al cerrar GodRemote (o a mano).
    OnClose,
}

impl LockMode {
    pub fn from_setting(minutes: u32) -> Self {
        match minutes {
            0 => LockMode::OnClose,
            minutes => LockMode::Idle(minutes),
        }
    }

    pub fn to_setting(self) -> u32 {
        match self {
            LockMode::Idle(minutes) => minutes.clamp(1, 24 * 60),
            LockMode::OnClose => 0,
        }
    }
}

/// Las dos opciones. `remembered` guarda los minutos mientras está elegido
/// «solo al cerrar», para volver a ellos.
pub fn settings_ui(ui: &mut egui::Ui, setting: &mut u32, remembered: &mut u32) {
    let mode = LockMode::from_setting(*setting);
    if let LockMode::Idle(minutes) = mode {
        *remembered = minutes;
    }
    if *remembered == 0 {
        *remembered = DEFAULT_MINUTES;
    }
    ui.horizontal(|ui| {
        if ui
            .radio(
                matches!(mode, LockMode::Idle(_)),
                tr("Bloquear el baúl tras"),
            )
            .on_hover_text(tr(
                "Sin teclado ni ratón en GodRemote durante ese tiempo, el baúl se bloquea. Las \
                 sesiones abiertas siguen; para conectar o reconectar con una contraseña guardada \
                 habrá que desbloquearlo",
            ))
            .clicked()
        {
            *setting = LockMode::Idle(*remembered).to_setting();
        }
        let mut minutes = *remembered;
        if ui
            .add_enabled(
                matches!(mode, LockMode::Idle(_)),
                Number::new(&mut minutes)
                    .range(1..=1440)
                    .suffix(tr(" min sin actividad")),
            )
            .changed()
        {
            *remembered = minutes;
            *setting = LockMode::Idle(minutes).to_setting();
        }
    });
    if ui
        .radio(
            mode == LockMode::OnClose,
            tr("Bloquear el baúl solo al cerrar GodRemote"),
        )
        .on_hover_text(tr(
            "El baúl sigue abierto mientras GodRemote esté abierto (y Bitwarden y las bases de \
             KeePass, que se bloquean con él). Se puede bloquear a mano en 🔐 Baúl ➡ Bloquear. \
             Quien use tu sesión de este equipo podrá conectar con las contraseñas guardadas",
        ))
        .clicked()
    {
        *setting = LockMode::OnClose.to_setting();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Settings;

    #[test]
    fn old_settings_read_the_same() {
        // La casilla desmarcada guardaba 0: ahora es «solo al cerrar».
        let old: Settings = serde_json::from_str(r#"{"bloqueo_baul": 0}"#).unwrap();
        assert_eq!(
            LockMode::from_setting(old.vault_autolock),
            LockMode::OnClose
        );
        let old: Settings = serde_json::from_str(r#"{"bloqueo_baul": 30}"#).unwrap();
        assert_eq!(
            LockMode::from_setting(old.vault_autolock),
            LockMode::Idle(30)
        );
        // Sin el ajuste, el de fábrica: 15 minutos.
        let none: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(
            LockMode::from_setting(none.vault_autolock),
            LockMode::Idle(DEFAULT_MINUTES)
        );
    }

    #[test]
    fn new_settings_are_stored_as_before() {
        // Una versión anterior lee lo mismo: 0 = no bloquear por inactividad.
        assert_eq!(LockMode::OnClose.to_setting(), 0);
        assert_eq!(LockMode::Idle(20).to_setting(), 20);
        assert_eq!(LockMode::Idle(0).to_setting(), 1);
        assert_eq!(LockMode::Idle(99_999).to_setting(), 24 * 60);
        let mut settings = Settings {
            vault_autolock: LockMode::OnClose.to_setting(),
            ..Default::default()
        };
        let text = serde_json::to_string(&settings).unwrap();
        assert!(text.contains(r#""bloqueo_baul":0"#), "{text}");
        settings = serde_json::from_str(&text).unwrap();
        assert_eq!(
            LockMode::from_setting(settings.vault_autolock),
            LockMode::OnClose
        );
    }

    #[test]
    fn switching_back_restores_the_minutes() {
        let ctx = egui::Context::default();
        let frame = |setting: &mut u32, remembered: &mut u32| {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                settings_ui(ui, setting, remembered);
            });
            output.textures_delta.clear();
        };
        let (mut setting, mut remembered) = (25, 0);
        // Un fotograma con «tras 25 min»: se recuerdan.
        frame(&mut setting, &mut remembered);
        assert_eq!(remembered, 25);
        setting = LockMode::OnClose.to_setting();
        frame(&mut setting, &mut remembered);
        assert_eq!((setting, remembered), (0, 25));
        assert_eq!(LockMode::Idle(remembered).to_setting(), 25);
    }
}
