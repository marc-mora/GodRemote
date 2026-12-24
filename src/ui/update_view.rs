//! Aviso de versión nueva en la interfaz: su parte de los ajustes (la
//! casilla, una línea con el estado y «Comprobar ahora») y esas líneas de
//! estado, que también enseña «Acerca de» (la última categoría de los
//! ajustes). Lo de descargarla e instalarla está en `updater_view`.

use egui::RichText;

use crate::i18n::tr;
use crate::theme::{Settings, ok_color, warn_color};
use crate::trf;
use crate::update_check::{self, RELEASES_URL, Status};

/// Versión que se está usando.
pub(super) const RUNNING: &str = env!("CARGO_PKG_VERSION");

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Un momento, para una frase: «hoy a las 10:32», «ayer a las 9:05»,
/// «mañana a las 8:00» o «el 2026-11-28 a las 9:05».
pub(super) fn when(secs: u64, now: u64) -> String {
    let local = |secs: u64| {
        chrono::DateTime::from_timestamp(secs.min(i64::MAX as u64) as i64, 0)
            .map(|at| at.with_timezone(&chrono::Local))
    };
    let (Some(at), Some(today)) = (local(secs), local(now)) else {
        return String::new();
    };
    let (day, today) = (at.date_naive(), today.date_naive());
    let time = at.format("%H:%M").to_string();
    if day == today {
        trf!("hoy a las {time}", time)
    } else if today.pred_opt() == Some(day) {
        trf!("ayer a las {time}", time)
    } else if today.succ_opt() == Some(day) {
        trf!("mañana a las {time}", time)
    } else {
        trf!(
            "el {date} a las {time}",
            date = at.format("%Y-%m-%d").to_string(),
            time
        )
    }
}

/// Cómo se pinta una línea del estado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    /// Todo bien.
    Good,
    /// Hay una versión nueva.
    News,
    /// No se pudo comprobar.
    Bad,
    /// Lo secundario (horas, detalle).
    Weak,
}

/// Las líneas que cuentan cómo está el aviso (sin pintar, para probarlas).
fn lines(status: &Status, now: u64, running: &str) -> Vec<(Tone, String)> {
    let mut out = Vec::new();
    if let Some(newer) = &status.newer {
        out.push((
            Tone::News,
            trf!(
                "Hay una versión nueva: {version} (tienes la {current})",
                version = newer,
                current = running
            ),
        ));
    }
    if status.checking {
        // (La línea con la rueda la pinta quien llama.)
        return out;
    }
    match (&status.failure, status.checked) {
        (Some(failure), checked) => {
            out.push((
                Tone::Bad,
                trf!(
                    "No se pudo comprobar: {reason}",
                    reason = failure.reason.describe()
                ),
            ));
            if let Some(detail) = &failure.detail {
                // (Puede llevar la dirección del proxy de salida.)
                let detail = crate::mask::foreign(detail);
                out.push((Tone::Weak, trf!("Detalle: {detail}", detail)));
            }
            let at = when(failure.at, now);
            out.push((
                Tone::Weak,
                match status.next.filter(|next| *next > now) {
                    Some(next) => trf!(
                        "Último intento: {at} · el siguiente, {next}",
                        at,
                        next = when(next, now)
                    ),
                    None => trf!("Último intento: {at}", at),
                },
            ));
            if let Some(checked) = checked {
                out.push((
                    Tone::Weak,
                    trf!(
                        "Última comprobación correcta: {at}",
                        at = when(checked, now)
                    ),
                ));
            }
        }
        (None, Some(checked)) => {
            let at = when(checked, now);
            let latest = status.latest.as_deref().unwrap_or(running);
            if status.newer.is_some() {
                out.push((Tone::Weak, trf!("Última comprobación: {at}", at)));
            } else if update_check::is_newer(running, latest) {
                out.push((
                    Tone::Good,
                    trf!(
                        "Última comprobación: {at} — tienes una versión más nueva que la \
                         última publicada ({version})",
                        at,
                        version = latest
                    ),
                ));
            } else {
                out.push((
                    Tone::Good,
                    trf!(
                        "Última comprobación: {at} — tienes la última versión ({version})",
                        at,
                        version = running
                    ),
                ));
            }
        }
        (None, None) => out.push((Tone::Weak, tr("Aún no se ha comprobado.").to_string())),
    }
    out
}

/// Pinta el estado del aviso. Si hay una versión nueva, con cómo va su
/// descarga y el enlace a la página.
pub(super) fn status_ui(ui: &mut egui::Ui, status: &Status) {
    if status.checking {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(12.0));
            ui.label(tr("Comprobando si hay una versión nueva…"));
        });
    }
    for (tone, text) in lines(status, now(), RUNNING) {
        let text = match tone {
            Tone::Good => RichText::new(text).color(ok_color()),
            Tone::News => RichText::new(text).color(warn_color()).strong(),
            Tone::Bad => RichText::new(text).color(ui.visuals().error_fg_color),
            Tone::Weak => RichText::new(text).weak(),
        };
        ui.add(egui::Label::new(text).wrap());
        if tone == Tone::News {
            super::updater_view::news_ui(ui);
            downloads_link(ui);
        }
    }
}

/// Enlace a la página de descargas (se abre en el navegador).
pub(super) fn downloads_link(ui: &mut egui::Ui) {
    if ui
        .link(tr("Abrir la página de descargas"))
        .on_hover_text(RELEASES_URL)
        .clicked()
    {
        // (Si el navegador no se abre, la dirección sigue a la vista.)
        let _ = crate::paths::open_url(RELEASES_URL);
    }
}

/// Lo que dice la edición sin aviso (la «SSH reforzada»).
pub(super) fn no_notice_text() -> String {
    trf!(
        "Esta edición («SSH reforzada») no consulta por sí misma si hay versiones nuevas, ni \
         las descarga: no lleva TLS y no se conecta a nada que no le pidas. Tienes la \
         {version}; las nuevas se publican en la página de descargas.",
        version = RUNNING
    )
}

/// Su parte de los ajustes, en General ➡ Actualizaciones.
pub(super) fn settings_part(ui: &mut egui::Ui, settings: &mut Settings) {
    if !update_check::AVAILABLE {
        ui.add(egui::Label::new(RichText::new(no_notice_text()).weak()).wrap());
        downloads_link(ui);
        return;
    }
    let check = update_check::current();
    let status = check.as_ref().map(|c| c.status());
    ui.horizontal(|ui| {
        ui.checkbox(
            &mut settings.check_updates,
            tr("Avisar cuando haya una versión nueva"),
        )
        .on_hover_text(tr(
            "Pregunta a github.com cuál es la última versión publicada: al arrancar y con \
             GodRemote abierto, como mucho una vez al día (si falla, lo reintenta a los 15 \
             minutos, a la hora y luego cada 6 horas). No envía ningún dato: solo la \
             petición, por el proxy de salida si lo hay",
        ));
        if let (Some(check), Some(status)) = (&check, &status)
            && status.available
            && ui
                .add_enabled(!status.checking, egui::Button::new(tr("Comprobar ahora")))
                .on_hover_text(tr(
                    "Pregunta ya a github.com, sin esperar a que toque (también con el aviso \
                     desactivado)",
                ))
                .clicked()
        {
            check.check_now();
        }
    });
    super::updater_view::settings_part(ui, settings);
    if let Some(status) = status.filter(|s| s.available) {
        ui.indent("update_status", |ui| status_ui(ui, &status));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update_check::{FailureInfo, Reason};

    const NOW: u64 = 1_800_000_000;

    fn texts(status: &Status, running: &str) -> Vec<String> {
        lines(status, NOW, running)
            .into_iter()
            .map(|(_, text)| text)
            .collect()
    }

    /// El detalle de un fallo puede llevar la dirección del proxy de salida.
    #[test]
    fn the_detail_of_a_failure_does_not_name_the_proxy() {
        let detail = "error sending request: http://zzuser@zzproxy.example.net:3128/";
        let failed = Status {
            available: true,
            failure: Some(FailureInfo {
                at: NOW - 120,
                reason: Reason::UnknownIssuer,
                detail: Some(detail.into()),
                count: 1,
            }),
            ..Status::default()
        };
        let shown = crate::mask::presenting(|| texts(&failed, "0.10.1"));
        assert!(!format!("{shown:?}").contains("zz"), "{shown:?}");
        let shown = crate::mask::plain_mode(|| texts(&failed, "0.10.1"));
        assert!(shown.iter().any(|t| t.contains(detail)));
    }

    #[test]
    fn the_status_says_what_happened() {
        // Nunca se ha comprobado.
        assert_eq!(
            texts(&Status::default(), "0.10.1"),
            ["Aún no se ha comprobado."]
        );

        // Al día.
        let ok = Status {
            available: true,
            checked: Some(NOW - 60),
            latest: Some("0.10.1".into()),
            next: Some(NOW + 86_000),
            ..Status::default()
        };
        let [line] = texts(&ok, "0.10.1").try_into().unwrap();
        assert!(
            line.starts_with("Última comprobación: hoy a las "),
            "{line}"
        );
        assert!(
            line.ends_with(" — tienes la última versión (0.10.1)"),
            "{line}"
        );
        // Una de desarrollo, más nueva que la publicada.
        let [line] = texts(&ok, "0.11.0").try_into().unwrap();
        assert!(
            line.ends_with("más nueva que la última publicada (0.10.1)"),
            "{line}"
        );

        // Hay una nueva.
        let news = Status {
            newer: Some("0.11.0".into()),
            latest: Some("0.11.0".into()),
            ..ok.clone()
        };
        let lines = lines(&news, NOW, "0.10.1");
        assert_eq!(
            lines[0],
            (
                Tone::News,
                "Hay una versión nueva: 0.11.0 (tienes la 0.10.1)".to_string()
            )
        );
        assert!(lines[1].1.starts_with("Última comprobación: hoy"));

        // Falló: el motivo, el detalle, cuándo y el siguiente intento.
        let failed = Status {
            failure: Some(FailureInfo {
                at: NOW - 120,
                reason: Reason::UnknownIssuer,
                detail: Some("invalid peer certificate: UnknownIssuer".into()),
                count: 1,
            }),
            next: Some(NOW - 120 + 15 * 60),
            ..ok.clone()
        };
        let lines = texts(&failed, "0.10.1");
        assert_eq!(
            lines[0],
            "No se pudo comprobar: certificado no válido: emitido por una autoridad \
             desconocida (¿un proxy de la empresa que inspecciona HTTPS?)"
        );
        assert_eq!(lines[1], "Detalle: invalid peer certificate: UnknownIssuer");
        assert!(
            lines[2].starts_with("Último intento: hoy a las "),
            "{}",
            lines[2]
        );
        assert!(lines[2].contains(" · el siguiente, "), "{}", lines[2]);
        assert!(lines[3].starts_with("Última comprobación correcta: hoy"));
        // Tras reiniciar, sin detalle (no se guarda) y sin consultas
        // automáticas (desactivado): solo el motivo y la hora.
        let after_restart = Status {
            failure: Some(FailureInfo {
                detail: None,
                ..failed.failure.clone().unwrap()
            }),
            checked: None,
            next: None,
            ..failed.clone()
        };
        let lines = texts(&after_restart, "0.10.1");
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].starts_with("Último intento: hoy a las "));
        assert!(!lines[1].contains("siguiente"));

        // Mientras pregunta, ni el fallo ni el «al día» de antes.
        let checking = Status {
            checking: true,
            ..failed
        };
        assert!(texts(&checking, "0.10.1").is_empty());
    }

    #[test]
    fn moments_are_said_relative_to_today() {
        let now = 1_800_000_000;
        assert!(when(now, now).starts_with("hoy a las "));
        assert!(when(now - 86_400, now).starts_with("ayer a las "));
        assert!(when(now + 86_400, now).starts_with("mañana a las "));
        let old = when(now - 10 * 86_400, now);
        assert!(old.starts_with("el 20") && old.contains(" a las "), "{old}");
    }
}
