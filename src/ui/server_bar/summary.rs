//! Resumen de avisos al final de la barra, a la derecha:
//! «⚠ /home:95% /:80% +2».
//!
//! Cada aviso va con su color (rojo si pasa del umbral de error, naranja si
//! solo del de aviso), primero los rojos y de mayor a menor; se enseñan como
//! mucho los dos más urgentes (y menos si no caben) y los demás se cuentan
//! en «+N». Pulsar un aviso abre su panel de detalle (el de discos para un
//! disco…); el triángulo, el del primero, y el «+N», el del primero que no
//! se enseña. Para que la barra no salte de ancho con cada muestra, el
//! resumen no encoge mientras avise de lo mismo.

use egui::{Color32, FontId, Id, RichText, Sense};

use super::panels::Panel;
use super::{Anchor, Anchors};
use crate::i18n::tr;
use crate::mask;
use crate::monitor::ServerBar;
use crate::monitor::alerts::{Alert, fitting};
use crate::theme;
use crate::trf;
use crate::ui::util;

/// Caracteres que se enseñan, como mucho, del nombre de cada aviso (un
/// punto de montaje largo se recorta por delante).
const MAX_LABEL: usize = 24;

/// Avisos que se enseñan como mucho, los más urgentes; el resto, en el «+N».
const MAX_SHOWN: usize = 2;

/// Cuántos avisos se enseñan y cuántos quedan para el «+N»: como mucho los
/// [`MAX_SHOWN`] más urgentes y los que quepan en `room`. `widths` es lo que
/// ocupa cada uno (con su separación) y `more`, lo que ocupa el «+N».
fn trim(widths: &[f32], room: f32, more: f32) -> (usize, usize) {
    let shown = fitting(widths, room, more, MAX_SHOWN);
    (shown, widths.len() - shown)
}

fn color(alert: &Alert) -> Color32 {
    if alert.critical {
        theme::error_color()
    } else {
        theme::warn_color()
    }
}

/// Dibuja el resumen al final de la barra (con una raya delante que lo
/// separa del resto) en, como mucho, `room` de ancho. Hay que llamarlo con
/// la barra puesta de derecha a izquierda.
pub(super) fn show(
    ui: &mut egui::Ui,
    font: &FontId,
    alerts: &[Alert],
    config: &ServerBar,
    room: f32,
    id: Id,
    anchors: &mut Anchors,
) {
    let Some(first) = alerts.first() else {
        return;
    };
    let gap = ui.spacing().item_spacing.x;
    let measure = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    };
    let icon = "⚠";
    // Lo que ocupa cada aviso con la separación que lo precede.
    let widths: Vec<f32> = alerts
        .iter()
        .map(|a| measure(&mask::names(&a.short_text(MAX_LABEL))) + gap)
        .collect();
    let icon_width = measure(icon);
    let more_width = measure(&format!("+{}", alerts.len())) + gap;
    let (shown, hidden) = trim(&widths, room - icon_width - gap, more_width);
    let needed: f32 = icon_width
        + widths[..shown].iter().sum::<f32>()
        + if hidden > 0 { more_width } else { 0.0 };

    // No encoge mientras avise de lo mismo (el valor cambia con cada
    // muestra; lo que se avisa, no tanto).
    let keys: Vec<String> = alerts.iter().map(Alert::key).collect();
    let width_id = id.with("ancho");
    let remembered = ui
        .data(|d| d.get_temp::<(Vec<String>, f32)>(width_id))
        .filter(|(last, _)| *last == keys)
        .map_or(0.0, |(_, width)| width);
    // (Pero si la barra se ha estrechado, lo recordado ya no vale: el
    // resumen no se come el sitio de los datos.)
    let width = needed.max(remembered.min(room));
    ui.data_mut(|d| d.insert_temp(width_id, (keys, width)));

    let all: Vec<String> = alerts
        .iter()
        .map(|a| format!("• {}", mask::names(&a.describe())))
        .collect();
    let thresholds = trf!(
        "Umbrales: aviso desde {aviso}, error desde {error}",
        aviso = util::percent(config.warn),
        error = util::percent(config.critical)
    );
    let hint = tr("Pulsa para ver el detalle");
    // El sitio del resumen se reserva de una vez al final de la barra; dentro
    // va de izquierda a derecha, como se lee.
    ui.allocate_ui_with_layout(
        egui::vec2(width, ui.available_height()),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            // El triángulo, con el color de lo peor.
            let key = Anchor::Alert(first.key());
            let panel = Panel::of(first.kind.item());
            let response = entry(
                ui,
                RichText::new(icon).font(font.clone()).color(color(first)),
                anchors.is_active(&key, panel),
            )
            .on_hover_text(format!(
                "{}\n{}\n\n{thresholds}\n\n{hint}",
                tr("Por encima de los umbrales de la barra:"),
                all.join("\n")
            ));
            anchors.note(key, panel, &response);
            for alert in &alerts[..shown] {
                let key = Anchor::Alert(alert.key());
                let panel = Panel::of(alert.kind.item());
                let text = RichText::new(mask::names(&alert.short_text(MAX_LABEL)))
                    .font(font.clone())
                    .color(color(alert));
                let response = entry(ui, text, anchors.is_active(&key, panel))
                    .on_hover_text(format!("{}\n\n{hint}", mask::names(&alert.describe())));
                anchors.note(key, panel, &response);
            }
            if let Some(rest) = alerts.get(shown..).filter(|h| !h.is_empty()) {
                let key = Anchor::Alert(rest[0].key());
                let panel = Panel::of(rest[0].kind.item());
                let text = RichText::new(format!("+{}", rest.len()))
                    .font(font.clone())
                    .weak();
                let lines: Vec<String> = rest
                    .iter()
                    .map(|a| format!("• {}", mask::names(&a.describe())))
                    .collect();
                let response = entry(ui, text, anchors.is_active(&key, panel))
                    .on_hover_text(format!("{}\n\n{hint}", lines.join("\n")));
                anchors.note(key, panel, &response);
            }
        },
    );
    ui.separator();
}

/// Un trozo del resumen que se puede pulsar: se resalta al pasar por encima
/// (y mientras su panel está abierto), como los datos de la barra.
fn entry(ui: &mut egui::Ui, text: RichText, active: bool) -> egui::Response {
    // El fondo va debajo del texto: se reserva su sitio antes de escribirlo.
    let background = ui.painter().add(egui::Shape::Noop);
    let response = ui
        .add(
            egui::Label::new(text)
                .selectable(false)
                .sense(Sense::click()),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() || active {
        let fill = if active {
            ui.visuals().widgets.active.weak_bg_fill
        } else {
            ui.visuals().widgets.hovered.weak_bg_fill
        };
        ui.painter().set(
            background,
            egui::epaint::RectShape::filled(response.rect.expand2(egui::vec2(3.0, 1.0)), 3.0, fill),
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::alerts::AlertKind;

    fn alert(label: &str, percent: f32) -> Alert {
        Alert {
            kind: AlertKind::Disk,
            label: label.into(),
            value: format!("{percent:.0}%"),
            percent,
            critical: percent >= 90.0,
            unlisted: false,
        }
    }

    #[test]
    fn at_most_two_alerts_and_the_rest_in_the_plus_n() {
        // Con sitio de sobra manda el tope de dos.
        let (room, more) = (1000.0, 20.0);
        let widths = |n: usize| vec![50.0; n];
        assert_eq!(trim(&widths(0), room, more), (0, 0));
        assert_eq!(trim(&widths(1), room, more), (1, 0));
        assert_eq!(trim(&widths(2), room, more), (2, 0));
        assert_eq!(trim(&widths(3), room, more), (2, 1));
        assert_eq!(trim(&widths(5), room, more), (2, 3));
        // Sin sitio para los dos se enseña uno, y los demás se cuentan.
        assert_eq!(trim(&widths(5), 90.0, more), (1, 4));
        // Ni para uno: siempre se enseña el primero (el más urgente).
        assert_eq!(trim(&widths(5), 10.0, more), (1, 4));
    }

    #[test]
    fn long_names_are_shortened() {
        // De cada aviso se escribe el nombre recortado a `MAX_LABEL`.
        let long = alert("/var/lib/docker/volumes/datos/_data", 95.0);
        assert_eq!(long.short_text(MAX_LABEL), "…/volumes/datos/_data:95%");
        assert_eq!(alert("/home", 80.0).short_text(MAX_LABEL), "/home:80%");
    }
}
