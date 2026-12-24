//! FTP en la aplicación: las filas de la ficha de un equipo FTP, abrir su
//! pestaña (el mismo explorador que SFTP) y recordar «no volver a avisar»
//! del aviso de sin cifrar.
//!
//! En la edición «SSH reforzada» (sin la característica `ftp`) los equipos
//! FTP se leen, se ven y se editan, pero al conectar se dice que esta
//! edición no tiene FTP.

use super::{App, TabKind};
use crate::i18n::tr;
use crate::model::{FtpSecurity, Node, Session};
use crate::sftp::SftpClient;
use crate::ui::util::masked_field;

/// Filas propias de FTP en la rejilla de la ficha: usuario (o anónimo) y
/// cifrado.
pub(super) fn session_rows(ui: &mut egui::Ui, s: &mut Session, user_hint: &str, width: f32) {
    if !crate::HAS_FTP {
        ui.label("");
        ui.vertical(|ui| {
            ui.set_max_width(width);
            ui.colored_label(
                crate::theme::warn_color(),
                tr(
                    "Esta edición («SSH reforzada») no tiene FTP: el equipo se guarda tal cual, \
                    pero para conectar hace falta la edición completa.",
                ),
            );
        });
        ui.end_row();
    }
    ui.label(tr("Usuario"));
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!s.ftp.anonymous, |ui| {
            masked_field(ui, &mut s.username, crate::mask::user, |field| {
                field.hint_text(user_hint).desired_width(width - 110.0)
            });
        });
        ui.checkbox(&mut s.ftp.anonymous, tr("Anónimo"))
            .on_hover_text(tr(
                "Entrar como «anonymous», sin contraseña (servidores de descargas públicas)",
            ));
    });
    ui.end_row();

    ui.label(tr("Cifrado"));
    ui.vertical(|ui| {
        // Las explicaciones, del ancho de los campos.
        ui.set_max_width(width);
        let before = s.ftp.security;
        egui::ComboBox::from_id_salt("ftp_security")
            .selected_text(tr(s.ftp.security.label()))
            .width(width)
            .show_ui(ui, |ui| {
                for security in FtpSecurity::ALL {
                    ui.selectable_value(&mut s.ftp.security, security, tr(security.label()));
                }
            });
        // Si el puerto era el de antes, pasa al del nuevo cifrado.
        if s.ftp.security != before && s.port == before.default_port() {
            s.port = s.ftp.security.default_port();
        }
        match s.ftp.security {
            FtpSecurity::Explicit => {
                ui.weak(tr(
                    "Conecta al puerto de siempre y pide TLS antes de enviar nada. El \
                     certificado se comprueba; si no es de una autoridad conocida, se pregunta \
                     la primera vez.",
                ));
            }
            FtpSecurity::Implicit => {
                ui.weak(tr(
                    "TLS desde el primer momento, normalmente en el puerto 990 (servidores \
                     antiguos).",
                ));
            }
            FtpSecurity::Plain => {
                ui.colored_label(
                    crate::theme::warn_color(),
                    tr(
                        "Sin cifrar: la contraseña y los ficheros viajan en claro. Se avisará \
                        antes de enviar la contraseña.",
                    ),
                );
                if s.ftp.plain_ok {
                    ui.checkbox(
                        &mut s.ftp.plain_ok,
                        tr("No avisar antes de enviar la contraseña sin cifrar"),
                    );
                }
            }
        }
    });
    ui.end_row();
}

impl App {
    /// La conexión FTP del explorador con un equipo: la de su pestaña o la
    /// de un panel izquierdo.
    pub(super) fn ftp_client(&self, session: &Session) -> Result<SftpClient, String> {
        #[cfg(not(feature = "ftp"))]
        {
            let _ = session;
            Err(tr(
                "Esta edición («SSH reforzada») no tiene FTP: abre este equipo con la edición \
                completa de GodRemote",
            )
            .to_string())
        }
        #[cfg(feature = "ftp")]
        {
            let via = self.route_for(session)?;
            let password = if crate::ftp::is_anonymous(session) {
                None
            } else {
                self.creds_for(session).password
            };
            Ok(crate::ftp::spawn(
                self.rt.handle(),
                session.clone(),
                password,
                via,
                self.asker(),
            ))
        }
    }

    /// Abre un equipo FTP en el explorador de ficheros.
    pub(super) fn open_ftp(&mut self, session: Session) {
        match self.ftp_client(&session) {
            Ok(client) => self.push_tab(
                format!("{} (FTP)", session.display_name()),
                Some(session),
                TabKind::Sftp(Box::new(super::sftp_view::SftpView::new(client))),
            ),
            Err(e) => self.notify(e, true),
        }
    }

    /// «No volver a avisar para este equipo» en el aviso de FTP sin cifrar
    /// (el de la pestaña o el de su panel izquierdo). Se guarda en el equipo
    /// y se apunta también en su pestaña, que es la que vuelve a conectar:
    /// un equipo que no está en el árbol no tiene otro sitio.
    pub(super) fn save_ftp_choices(&mut self) {
        let mut changed = false;
        for tab in &mut self.tabs {
            let TabKind::Sftp(view) = &mut tab.kind else {
                continue;
            };
            let right = std::mem::take(&mut view.requests.plain_ok)
                .then(|| {
                    tab.session.as_mut().map(|session| {
                        session.ftp.plain_ok = true;
                        session.id
                    })
                })
                .flatten();
            let left = std::mem::take(&mut view.requests.left_plain_ok)
                .then(|| view.left_session())
                .flatten();
            for id in [right, left].into_iter().flatten() {
                if !crate::share::is_shared(id)
                    && let Some(Node::Session(session)) = self.tree.find_mut(id)
                {
                    session.ftp.plain_ok = true;
                    changed = true;
                }
            }
        }
        if changed {
            self.save_tree();
        }
    }
}
