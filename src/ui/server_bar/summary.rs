//! Resumen de avisos al principio de la barra: «⚠ /:80% /home:95% +2».
//!
//! Cada aviso va con su color (rojo si pasa del umbral de error, naranja si
//! solo del de aviso), primero los rojos y de mayor a menor; lo que no cabe
//! se cuenta en «+N». Pulsar un aviso abre su panel de detalle (el de discos
//! para un disco…); el triángulo, el del primero, y el «+N», el del primero
//! que no cabe. Para que la barra no salte de ancho con cada muestra, el
//! resumen no encoge mientras avise de lo mismo.

use egui::{Color32, FontId, Id, RichText, Sense};

use super::panels::Panel;
use super::{Anchor, Anchors};
use crate::i18n::tr;
use crate::monitor::ServerBar;
use crate::monitor::alerts::{Alert, fitting};
use crate::theme;
use crate::trf;
use crate::ui::util;

/// Caracteres que se enseñan, como mucho, del nombre de cada aviso (un
/// punto de montaje largo se recorta por delante).
const MAX_LABEL: usize = 24;

fn color(alert: &Alert) -> Color32 {
    if alert.critical {
        theme::error_color()
    } else {
        theme::warn_color()
    }
}

/// Dibuja el resumen (con una raya detrás que lo separa del resto) en, como
/// mucho, `room` de ancho.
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
    let widths: Vec<f32> = alerts
        .iter()
        .map(|a| measure(&a.short_text(MAX_LABEL)) + gap)
        .collect();
    let more_width = measure(&format!("+{}", alerts.len())) + gap;
    let shown = fitting(&widths, room - measure(icon) - gap, more_width);

    // No encoge mientras avise de lo mismo (el valor cambia con cada
    // muestra; lo que se avisa, no tanto).
    let keys: Vec<String> = alerts.iter().map(Alert::key).collect();
    let width_id = id.with("ancho");
    let min_width = ui
        .data(|d| d.get_temp::<(Vec<String>, f32)>(width_id))
        .filter(|(last, _)| *last == keys)
        .map_or(0.0, |(_, width)| width);

    let all: Vec<String> = alerts
        .iter()
        .map(|a| format!("• {}", a.describe()))
        .collect();
    let thresholds = trf!(
        "Umbrales: aviso desde {aviso}, error desde {error}",
        aviso = util::percent(config.warn),
        error = util::percent(config.critical)
    );
    let hint = tr("Pulsa para ver el detalle");
    let inner = ui.horizontal_centered(|ui| {
        ui.set_min_width(min_width);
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
            let text = RichText::new(alert.short_text(MAX_LABEL))
                .font(font.clone())
                .color(color(alert));
            let response = entry(ui, text, anchors.is_active(&key, panel))
                .on_hover_text(format!("{}\n\n{hint}", alert.describe()));
            anchors.note(key, panel, &response);
        }
        if let Some(hidden) = alerts.get(shown..).filter(|h| !h.is_empty()) {
            let key = Anchor::Alert(hidden[0].key());
            let panel = Panel::of(hidden[0].kind.item());
            let text = RichText::new(format!("+{}", hidden.len()))
                .font(font.clone())
                .weak();
            let lines: Vec<String> = hidden
                .iter()
                .map(|a| format!("• {}", a.describe()))
                .collect();
            let response = entry(ui, text, anchors.is_active(&key, panel))
                .on_hover_text(format!("{}\n\n{hint}", lines.join("\n")));
            anchors.note(key, panel, &response);
        }
    });
    let width = inner.response.rect.width().max(min_width);
    ui.data_mut(|d| d.insert_temp(width_id, (keys, width)));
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
