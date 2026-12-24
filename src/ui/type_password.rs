//! «Teclear › La contraseña de este equipo»: de dónde sale la contraseña y a
//! qué pestaña va. Es la que se escribió al abrir una conexión temporal o la
//! del baúl; si el baúl está bloqueado, antes se pide desbloquearlo. Cómo se
//! teclea está en [`super::desktop_view`].

use super::credentials_view::AfterUnlock;
use super::desktop_view::KnownPassword;
use super::{App, TabKind, VaultDialog};
use crate::desktop::typing::TypedText;
use crate::i18n::tr;
use crate::model::Session;
use crate::vault::Vault;

/// La contraseña con la que se entra en este equipo, si se tiene a mano. La
/// de una conexión temporal va con ella, y manda sobre la del baúl (igual que
/// al conectar).
fn password(session: &Session, vault: Option<&Vault>) -> Option<String> {
    let typed = session.secrets.as_ref().map(|s| s.password());
    typed
        .filter(|password| !password.is_empty())
        .or_else(|| Some(vault?.get(&session.password_key())?.to_string()))
        .filter(|password| !password.is_empty())
}

/// Qué se sabe de la contraseña de este equipo, para ofrecer teclearla.
/// `vault_exists`: hay baúl (se mira en el disco, así que solo si hace falta).
pub(super) fn known_password(
    session: Option<&Session>,
    vault: Option<&Vault>,
    vault_exists: impl FnOnce() -> bool,
) -> KnownPassword {
    let Some(session) = session else {
        return KnownPassword::Missing;
    };
    if password(session, vault).is_some() {
        return KnownPassword::Ready;
    }
    // Una conexión temporal no guarda nada en el baúl: solo puede salir de él
    // la de una credencial.
    let in_vault = !session.temporary || session.credential.is_some();
    if vault.is_none() && in_vault && vault_exists() {
        KnownPassword::Locked
    } else {
        KnownPassword::Missing
    }
}

impl App {
    /// Teclea en la pestaña `id` la contraseña de su equipo, que se acaba de
    /// pedir en su menú. Con el baúl bloqueado, la deja para cuando se
    /// desbloquee.
    pub(super) fn type_password(&mut self, id: u64) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        let (Some(session), TabKind::Desktop(view)) = (&tab.session, &mut tab.kind) else {
            return;
        };
        let vault = self.vault.as_ref();
        if let Some(password) = password(session, vault) {
            view.type_password(TypedText::password(&password));
            return;
        }
        let exists = || Vault::exists(&crate::paths::vault_file());
        if known_password(Some(session), vault, exists) != KnownPassword::Locked {
            view.typing_notice(
                tr("En el baúl no hay ninguna contraseña de este equipo"),
                true,
            );
            return;
        }
        if self.vault_dialog.is_none() {
            self.vault_dialog = Some(VaultDialog::Unlock {
                password: String::new(),
                error: Some(
                    tr("Para teclear la contraseña de este equipo, desbloquea el baúl.").into(),
                ),
                focus: true,
            });
        }
        self.after_unlock.push(AfterUnlock::TypePassword(id));
    }

    /// Cerrado el diálogo del baúl, teclea la contraseña que lo esperaba (si
    /// se ha seguido sin él, no hay qué teclear). El baúl se pide en la
    /// ventana principal: si la pestaña va suelta, la suya vuelve al frente.
    pub(super) fn type_password_after_unlock(&mut self, id: u64) {
        if self.vault.is_some() {
            self.type_password(id);
        }
        if self.detach.has(id)
            && let Some(index) = self.tabs.iter().position(|tab| tab.id == id)
        {
            self.show_tab(index);
        }
    }

    /// Lo de «Teclear» en cada fotograma, antes de que nadie mire los
    /// eventos: recoger el portapapeles que se haya pedido y parar en las
    /// pestañas que ya no se ven.
    pub(super) fn typing_tick(&mut self, ctx: &egui::Context) {
        for tab in &mut self.tabs {
            if let TabKind::Desktop(view) = &mut tab.kind {
                view.typing_tick(ctx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temporary::Secrets;

    fn vault(entries: &[(String, &str)]) -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = Vault::create(&dir.path().join("vault.json"), "maestra").unwrap();
        for (key, value) in entries {
            vault.set(key, value).unwrap();
        }
        (dir, vault)
    }

    fn temporary(password: &str) -> Session {
        let mut secrets = Secrets::default();
        secrets.password = password.into();
        secrets.passphrase = "la de la clave".into();
        Session {
            temporary: true,
            secrets: secrets.held(),
            ..Session::default()
        }
    }

    #[test]
    fn it_is_the_password_of_the_host_or_the_one_typed_for_a_temporary_one() {
        let session = Session::default();
        let other = Session::default();
        let with_credential = Session {
            credential: Some(uuid::Uuid::new_v4()),
            ..Session::default()
        };
        let (_dir, vault) = vault(&[
            (session.password_key(), "la del equipo"),
            (session.passphrase_key(), "la de la clave"),
            (with_credential.password_key(), "la de la credencial"),
        ]);
        let vault = Some(&vault);
        let is = |session: &Session, vault, expected: Option<&str>| {
            assert_eq!(password(session, vault).as_deref(), expected);
        };
        is(&session, vault, Some("la del equipo"));
        is(&with_credential, vault, Some("la de la credencial"));
        is(&other, vault, None);
        is(&session, None, None);
        // La que se escribió al abrirla, esté como esté el baúl. (La
        // passphrase de una clave no es la contraseña del equipo.)
        is(&temporary("escrita"), None, Some("escrita"));
        is(&temporary(""), vault, None);
    }

    #[test]
    fn it_is_offered_only_if_it_can_be_had() {
        let session = Session::default();
        let (_dir, vault) = vault(&[(session.password_key(), "secreta")]);
        let known = |session: &Session, vault, exists: bool| {
            known_password(Some(session), vault, move || exists)
        };
        assert_eq!(known(&session, Some(&vault), true), KnownPassword::Ready);
        // Bloqueado no se sabe si está: se ofrece, y se pide desbloquearlo.
        assert_eq!(known(&session, None, true), KnownPassword::Locked);
        // Sin baúl, o sin ella dentro, no.
        assert_eq!(known(&session, None, false), KnownPassword::Missing);
        let other = Session::default();
        assert_eq!(known(&other, Some(&vault), true), KnownPassword::Missing);

        // Una temporal no guarda nada en el baúl…
        let typed = temporary("escrita");
        assert_eq!(known(&typed, None, true), KnownPassword::Ready);
        let mut blank = temporary("");
        assert_eq!(known(&blank, None, true), KnownPassword::Missing);
        // …salvo que use una credencial suya.
        blank.credential = Some(uuid::Uuid::new_v4());
        assert_eq!(known(&blank, None, true), KnownPassword::Locked);

        // Una pestaña sin equipo.
        assert_eq!(known_password(None, None, || true), KnownPassword::Missing);
    }

    #[test]
    fn the_disk_is_looked_at_only_when_needed() {
        let session = temporary("escrita");
        let look = || -> bool { panic!("no hacía falta mirar si hay baúl") };
        assert_eq!(
            known_password(Some(&session), None, look),
            KnownPassword::Ready
        );
    }
}
