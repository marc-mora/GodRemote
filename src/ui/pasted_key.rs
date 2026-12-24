//! Claves privadas pegadas en la ficha del equipo: en lugar de dar la ruta
//! de un fichero, se pega el texto de la clave y se guarda cifrado en el
//! baúl como una credencial más (véase [`crate::credentials`]).
//!
//! La ficha solo guarda el identificador de esa credencial
//! ([`crate::model::Session::key_credential`]); al conectar, la clave sale
//! del baúl en memoria. Varios equipos pueden usar la misma.

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::credentials;
use crate::i18n::tr;
use crate::keys::PastedKey;
use crate::mask;
use crate::model::Session;
use crate::theme::{error_color, ok_color, warn_color};
use crate::vault::Vault;

/// Una clave recién pegada, todavía sin guardar: se guarda en el baúl al
/// guardar la ficha (o no se guarda nunca, si la conexión es temporal).
pub struct Pasted {
    pub name: String,
    pub text: Zeroizing<String>,
    pub passphrase: Zeroizing<String>,
    pub info: PastedKey,
}

/// Ancho con el que se enseña una huella SHA-256 (cabe en dos líneas).
const FINGERPRINT_WIDTH: f32 = 370.0;

/// Una huella (o cualquier texto largo sin espacios) en gris, partida en
/// varias líneas en vez de salirse del ancho del campo. Dentro de una
/// rejilla, egui no parte el texto si no se le dice (y el ancho sale del
/// `ui`, no de la celda).
pub(super) fn weak_wrapped(ui: &mut egui::Ui, text: &str, width: f32) {
    ui.scope(|ui| {
        ui.set_max_width(width);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        ui.add(egui::Label::new(egui::RichText::new(text).weak()).wrap());
    });
}

/// Campo «Clave privada» de la ficha cuando la clave puede venir pegada.
#[derive(Default)]
pub struct PastedKeyField {
    /// El formulario de pegar está abierto.
    pasting: bool,
    name: String,
    text: Zeroizing<String>,
    passphrase: Zeroizing<String>,
    error: Option<String>,
    /// Lo pegado y comprobado, a falta de guardarlo.
    pending: Option<Pasted>,
}

impl PastedKeyField {
    /// La clave pegada que falta por guardar (para una conexión temporal,
    /// que no la guarda en el baúl).
    pub fn pending(&self) -> Option<&Pasted> {
        self.pending.as_ref()
    }

    /// Pinta la fila. Devuelve `true` si la clave viene pegada: entonces se
    /// encarga también de la passphrase y la ficha no pinta el fichero.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        session: &mut Session,
        vault: Option<&Vault>,
        width: f32,
    ) -> bool {
        let pasted = session.key_credential.is_some() || self.pending.is_some();
        ui.horizontal(|ui| {
            if ui
                .selectable_label(!pasted, tr("En un fichero"))
                .on_hover_text(tr("La clave es un fichero de este equipo"))
                .clicked()
            {
                session.key_credential = None;
                self.forget();
            }
            if ui
                .selectable_label(pasted, tr("Pegada en el baúl"))
                .on_hover_text(tr(
                    "El texto de la clave se guarda cifrado en el baúl, sin ningún fichero \
                     suelto en el disco",
                ))
                .clicked()
                && !pasted
            {
                // Sin elegir todavía (como en el selector de credenciales).
                session.key_credential = Some(Uuid::nil());
            }
        });
        if !pasted {
            return false;
        }
        self.pasted_ui(ui, session, vault, width);
        true
    }

    /// Lo que se enseña cuando la clave viene pegada.
    fn pasted_ui(
        &mut self,
        ui: &mut egui::Ui,
        session: &mut Session,
        vault: Option<&Vault>,
        width: f32,
    ) {
        if let Some(pending) = &self.pending {
            let (name, what) = (pending.name.clone(), pending.info.describe());
            let mut remove = false;
            ui.horizontal(|ui| {
                ui.colored_label(ok_color(), format!("🔑 {}", mask::credential(&name)));
                ui.weak(what);
                remove = ui
                    .small_button(tr("Quitar"))
                    .on_hover_text(tr("Olvidar la clave pegada"))
                    .clicked();
            });
            if remove {
                session.key_credential = Some(Uuid::nil());
                self.forget();
            }
            ui.weak(match vault.is_some() {
                true => tr("Se guardará en el baúl al guardar la ficha."),
                false => {
                    tr("Baúl bloqueado: no se podrá guardar (sí sirve para una conexión temporal).")
                }
            });
            return;
        }
        let Some(vault) = vault else {
            ui.colored_label(
                warn_color(),
                tr("Baúl bloqueado: desbloquéalo para ver o elegir la clave guardada."),
            );
            self.paste_button(ui, width);
            return;
        };
        // Las claves que ya hay en el baúl, para elegir una.
        let list = credentials::keys(vault);
        let chosen = session.key_credential.filter(|id| !id.is_nil());
        let selected = match chosen {
            Some(id) => match list.iter().find(|c| c.id == id) {
                Some(c) => mask::credential(&c.name).into_owned(),
                None => tr("(clave borrada: elige otra)").to_string(),
            },
            None => tr("(sin elegir)").to_string(),
        };
        egui::ComboBox::from_id_salt("pasted_key_picker")
            .selected_text(selected)
            .width(width)
            .show_ui(ui, |ui| {
                if list.is_empty() {
                    ui.weak(tr("No hay ninguna clave pegada en el baúl todavía"));
                }
                for credential in &list {
                    let name = mask::credential(&credential.name);
                    let label = match credentials::private_key(vault, credential.id)
                        .and_then(|text| crate::keys::inspect_text(text).ok())
                    {
                        Some(info) => format!("🔑 {name}  ({})", info.describe()),
                        None => format!("🔑 {name}"),
                    };
                    if ui
                        .selectable_label(chosen == Some(credential.id), label)
                        .clicked()
                    {
                        session.key_credential = Some(credential.id);
                    }
                }
            });
        if let Some(id) = chosen
            && let Some(info) =
                credentials::private_key(vault, id).and_then(|t| crate::keys::inspect_text(t).ok())
        {
            ui.weak(info.describe());
            if !info.fingerprint.is_empty() {
                weak_wrapped(ui, &info.fingerprint, FINGERPRINT_WIDTH);
            }
            ui.weak(if credentials::has_secret(vault, id) {
                tr("Su passphrase también está en el baúl.")
            } else {
                tr("Sin passphrase guardada.")
            });
        }
        self.paste_button(ui, width);
    }

    /// El botón «Pegar una clave…» y, abierto, su formulario.
    fn paste_button(&mut self, ui: &mut egui::Ui, width: f32) {
        if !self.pasting {
            if ui
                .button(tr("🔑 Pegar una clave…"))
                .on_hover_text(tr(
                    "Pega el texto de una clave privada (OpenSSH, PEM o PuTTY) en vez de dar un \
                     fichero",
                ))
                .clicked()
            {
                self.pasting = true;
                self.error = None;
            }
            return;
        }
        ui.scope(|ui| {
            ui.set_max_width(width.max(FINGERPRINT_WIDTH));
            ui.label(tr("Nombre de la clave"));
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text(tr("p. ej. clave de producción"))
                    .desired_width(width),
            );
            ui.add(
                egui::TextEdit::multiline(&mut *self.text)
                    .font(egui::TextStyle::Monospace)
                    .desired_rows(5)
                    .desired_width(width)
                    .hint_text(tr("pega aquí el texto de la clave (-----BEGIN …)")),
            );
            let info =
                (!self.text.trim().is_empty()).then(|| crate::keys::inspect_text(&self.text));
            match &info {
                Some(Ok(info)) => {
                    ui.colored_label(ok_color(), info.describe());
                    if !info.fingerprint.is_empty() {
                        weak_wrapped(ui, &info.fingerprint, FINGERPRINT_WIDTH);
                    }
                }
                Some(Err(e)) => {
                    ui.colored_label(error_color(), format!("{e:#}"));
                }
                None => {
                    ui.weak(tr("OpenSSH, PEM o PuTTY (.ppk)."));
                }
            }
            if matches!(&info, Some(Ok(info)) if info.encrypted) {
                ui.add(
                    egui::TextEdit::singleline(&mut *self.passphrase)
                        .password(true)
                        .hint_text(tr("passphrase de la clave"))
                        .desired_width(width),
                );
            }
            ui.horizontal(|ui| {
                if ui.button(tr("Usar esta clave")).clicked() {
                    match self.accept() {
                        Ok(()) => self.pasting = false,
                        Err(e) => self.error = Some(e),
                    }
                }
                if ui.button(tr("Cancelar")).clicked() {
                    self.pasting = false;
                    self.error = None;
                    self.text.clear();
                    self.passphrase.clear();
                }
            });
            if let Some(error) = &self.error {
                ui.colored_label(error_color(), error);
            }
        });
    }

    /// Comprueba lo pegado y lo deja listo para guardar.
    fn accept(&mut self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(tr("Ponle un nombre a la clave").into());
        }
        let info = crate::keys::inspect_text(&self.text).map_err(|e| format!("{e:#}"))?;
        crate::keys::check_passphrase(&self.text, &self.passphrase)
            .map_err(|e| format!("{e:#}"))?;
        self.pending = Some(Pasted {
            name: self.name.trim().to_string(),
            text: std::mem::take(&mut self.text),
            passphrase: std::mem::take(&mut self.passphrase),
            info,
        });
        self.error = None;
        Ok(())
    }

    /// Olvida lo pegado y lo escrito.
    fn forget(&mut self) {
        self.pending = None;
        self.pasting = false;
        self.error = None;
        self.text.clear();
        self.passphrase.clear();
    }

    /// Guarda en el baúl la clave pegada, si hay alguna sin guardar, y el
    /// equipo pasa a usarla. Se llama al guardar la ficha.
    pub fn commit(
        &mut self,
        session: &mut Session,
        vault: Option<&mut Vault>,
    ) -> Result<(), String> {
        let Some(pending) = &self.pending else {
            return Ok(());
        };
        let Some(vault) = vault else {
            return Err(tr("Baúl bloqueado: la clave pegada no se puede guardar").into());
        };
        let (id, _) =
            credentials::create_key(vault, &pending.name, &pending.text, &pending.passphrase)
                .map_err(|e| format!("{e:#}"))?;
        session.key_credential = Some(id);
        self.name.clear();
        self.forget();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_text() -> String {
        let dir = tempfile::tempdir().unwrap();
        let key = crate::keys::generate(
            dir.path(),
            "id",
            crate::keys::KeyAlgorithm::Ed25519,
            "",
            Some("frase"),
        )
        .unwrap();
        std::fs::read_to_string(&key.path).unwrap()
    }

    #[test]
    fn a_pasted_key_is_checked_before_being_kept() {
        // Sin nombre no se acepta.
        let mut field = PastedKeyField {
            text: Zeroizing::new(key_text()),
            passphrase: Zeroizing::new("frase".into()),
            ..Default::default()
        };
        assert!(field.accept().is_err());
        field.name = "  producción  ".into();
        // Con passphrase equivocada tampoco.
        field.passphrase = Zeroizing::new("mala".into());
        assert!(field.accept().is_err());
        field.passphrase = Zeroizing::new("frase".into());
        field.accept().unwrap();
        let pending = field.pending().expect("clave pegada");
        assert_eq!(pending.name, "producción");
        assert!(pending.info.encrypted);
        // El texto se ha movido al pendiente: el formulario queda vacío.
        assert!(field.text.is_empty() && field.passphrase.is_empty());

        // Y se guarda en el baúl al guardar la ficha.
        let dir = tempfile::tempdir().unwrap();
        let mut vault = Vault::create(&dir.path().join("vault.json"), "maestra").unwrap();
        let mut session = Session::default();
        field.commit(&mut session, Some(&mut vault)).unwrap();
        let id = session.key_credential.expect("credencial de la clave");
        assert!(
            credentials::private_key(&vault, id)
                .unwrap()
                .contains("BEGIN")
        );
        assert_eq!(credentials::secret(&vault, id), Some("frase"));
        assert!(credentials::get(&vault, id).unwrap().private_key);
        assert!(field.pending().is_none());

        // Lo que no es una clave no llega nunca al baúl.
        let mut field = PastedKeyField {
            name: "basura".into(),
            text: Zeroizing::new("no soy una clave".into()),
            ..Default::default()
        };
        assert!(field.accept().is_err());
        let mut session = Session::default();
        field.commit(&mut session, Some(&mut vault)).unwrap();
        assert!(session.key_credential.is_none());
        assert_eq!(credentials::keys(&vault).len(), 1);
    }

    #[test]
    fn without_the_vault_the_pasted_key_cannot_be_saved() {
        let mut field = PastedKeyField {
            name: "clave".into(),
            text: Zeroizing::new(key_text()),
            passphrase: Zeroizing::new("frase".into()),
            ..Default::default()
        };
        field.accept().unwrap();
        let mut session = Session::default();
        assert!(field.commit(&mut session, None).is_err());
        assert!(session.key_credential.is_none());
    }
}
