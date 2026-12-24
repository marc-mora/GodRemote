//! Las barras de los paneles en ventanas estrechas: nada queda encima de nada.

use super::*;

const HOST: &str = "administrador del servidor de la tienda";

/// Lo que se ve por encima de las listas, sin las rutas (que en un campo
/// estrecho se cortan) y sin lo que va escrito en las columnas.
fn bars(h: &Harness, paths: &[&str]) -> Vec<(String, egui::Rect)> {
    let bottom = h.rect_of("Nombre").top();
    let above = h.texts.iter().filter(|(text, rect)| {
        rect.bottom() < bottom && !text.is_empty() && !paths.contains(&text.as_str())
    });
    above.cloned().collect()
}

fn assert_apart(h: &Harness, paths: &[&str]) {
    let width = h.size.x;
    let texts = bars(h, paths);
    for (n, (text, rect)) in texts.iter().enumerate() {
        assert!(rect.right() <= width, "{width}: {text:?} se sale: {rect:?}");
        for (other, over) in &texts[n + 1..] {
            let both = rect.intersect(*over);
            assert!(
                both.width() <= 0.5 || both.height() <= 0.5,
                "{width}: {text:?} {rect:?} y {other:?} {over:?}"
            );
        }
    }
    // Y ningún botón encima de una ruta.
    for path in paths {
        let at = h.rect_of(path).left_center();
        for (text, rect) in &texts {
            assert!(!rect.contains(at), "{width}: {text:?} tapa {path:?}");
        }
    }
}

#[test]
fn nothing_overlaps_in_a_narrow_window() {
    let mut h = Harness::new();
    h.view.host = HOST.into();
    h.view.linked = true;
    h.event(SftpEvent::Sudo {
        on: true,
        error: None,
    });
    let local = h.view.local_edit.clone();
    for width in (680..=1400).rev().step_by(40) {
        h.size.x = width as f32;
        h.settle();
        assert_apart(&h, &["/srv/datos", &local]);
        for button in ["⬅ Descargar", "Subir ➡", "Sincronizar…", "sudo", "🗑"] {
            assert!(h.sees(button), "{width}: {button}");
        }
    }
    // Con sitio, cada panel vuelve a tener sus dos filas.
    let row = |h: &Harness, text: &str| h.rect_of(text).center().y;
    h.size.x = 1400.0;
    h.settle();
    assert!((row(&h, "/srv/datos") - row(&h, "🗑")).abs() < 4.0);
    assert!((row(&h, "Este equipo") - row(&h, "Subir ➡")).abs() < 4.0);
}
