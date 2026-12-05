//! Lo seleccionado en una lista del explorador y las formas de marcarlo con
//! el ratón y el teclado: arrastrar un rectángulo por el hueco de la lista,
//! Mayús+clic para un rango, Ctrl+clic de uno en uno, `Ctrl+A` para todo y
//! Escape (o un clic en el hueco) para desmarcar.
//!
//! El orden que cuenta es el que se ve (la lista ordenada y filtrada, véase
//! [`super::arrange`]), no el interno: el rango de Mayús+clic va de lo
//! último pulsado a lo pulsado ahora tal como están pintados.

use std::collections::BTreeSet;

/// Lo seleccionado en una lista, con lo que hace falta para marcar rangos y
/// rectángulos. Se lee como el conjunto de nombres que la forman.
#[derive(Debug, Default)]
pub(crate) struct Selection {
    names: BTreeSet<String>,
    /// Último elemento pulsado: desde él cuenta el rango de Mayús+clic.
    anchor: Option<String>,
    /// Rectángulo que se está arrastrando por el hueco de la lista.
    band: Option<Band>,
}

/// El rectángulo de selección mientras se arrastra.
#[derive(Debug)]
struct Band {
    /// Dónde empezó el arrastre (en coordenadas de la pantalla).
    origin: egui::Pos2,
    /// Lo que estaba marcado al empezar: con Ctrl o Mayús se suma a ello.
    base: BTreeSet<String>,
}

impl std::ops::Deref for Selection {
    type Target = BTreeSet<String>;

    fn deref(&self) -> &BTreeSet<String> {
        &self.names
    }
}

/// Cómo cambia la selección un clic, según las teclas que lo acompañen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mods {
    /// Ctrl (⌘ en macOS): suma o quita de uno en uno.
    pub ctrl: bool,
    /// Mayús: marca el rango desde lo último pulsado.
    pub shift: bool,
}

impl Mods {
    #[cfg(test)]
    pub(crate) const NONE: Self = Self {
        ctrl: false,
        shift: false,
    };

    pub(crate) fn of(input: &egui::InputState) -> Self {
        let m = input.modifiers;
        Self {
            ctrl: m.command || m.ctrl,
            shift: m.shift,
        }
    }
}

impl Selection {
    /// Desmarca todo (y olvida desde dónde contaba el rango).
    pub(crate) fn clear(&mut self) {
        self.names.clear();
        self.anchor = None;
    }

    /// Deja marcado solo lo que siga cumpliendo la condición.
    pub(crate) fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.names.retain(|name| keep(name));
        if let Some(anchor) = &self.anchor
            && !keep(anchor)
        {
            self.anchor = None;
        }
    }

    /// Marca solo ese elemento (al arrastrarlo, al abrir su menú…).
    pub(crate) fn only(&mut self, name: &str) {
        self.names.clear();
        self.names.insert(name.to_string());
        self.anchor = Some(name.to_string());
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.names.iter().cloned().collect()
    }

    /// Un clic sobre `name`, estando a la vista `shown` en ese orden.
    pub(crate) fn clicked(&mut self, shown: &[&str], name: &str, mods: Mods) {
        match (mods.shift, mods.ctrl) {
            // Mayús: el rango desde lo último pulsado sustituye la
            // selección; con Ctrl además, se suma a lo que ya había. El
            // ancla no se mueve, para poder estirar el rango otra vez.
            (true, ctrl) => match self.range(shown, name) {
                Some(range) => {
                    if !ctrl {
                        self.names.clear();
                    }
                    self.names.extend(range);
                }
                None => self.only(name),
            },
            // Ctrl: suma o quita ese elemento.
            (false, true) => {
                if !self.names.remove(name) {
                    self.names.insert(name.to_string());
                }
                self.anchor = Some(name.to_string());
            }
            (false, false) => self.only(name),
        }
    }

    /// Un clic con el botón derecho: el menú actúa sobre la selección, así
    /// que la entrada pulsada pasa a serlo si no formaba parte de ella.
    pub(crate) fn right_clicked(&mut self, name: &str) {
        if !self.names.contains(name) {
            self.only(name);
        }
    }

    /// Lo que va de lo último pulsado a `name`, tal como se ve; `None` si no
    /// hay desde dónde contar (o ya no está a la vista).
    fn range(&self, shown: &[&str], name: &str) -> Option<Vec<String>> {
        let anchor = self.anchor.as_deref()?;
        let from = shown.iter().position(|n| *n == anchor)?;
        let to = shown.iter().position(|n| *n == name)?;
        let (first, last) = (from.min(to), from.max(to));
        Some(shown[first..=last].iter().map(|n| n.to_string()).collect())
    }

    /// `Ctrl+A`: todo lo que se ve de ese panel.
    pub(crate) fn all(&mut self, shown: &[&str]) {
        self.names = shown.iter().map(|n| n.to_string()).collect();
        self.anchor = shown.last().map(|n| n.to_string());
    }

    pub(crate) fn banding(&self) -> bool {
        self.band.is_some()
    }

    /// Empieza a arrastrar un rectángulo desde `origin`. Con Ctrl o Mayús se
    /// suma a lo que ya estaba marcado; sin ellas, se empieza de cero.
    pub(crate) fn band_start(&mut self, origin: egui::Pos2, mods: Mods) {
        let base = if mods.ctrl || mods.shift {
            self.names.clone()
        } else {
            BTreeSet::new()
        };
        self.band = Some(Band { origin, base });
    }

    /// El rectángulo que cubre el arrastre ahora mismo.
    pub(crate) fn band_rect(&self, pointer: egui::Pos2) -> Option<egui::Rect> {
        let band = self.band.as_ref()?;
        Some(egui::Rect::from_two_pos(band.origin, pointer))
    }

    /// Lo que toca el rectángulo pasa a estar marcado (y lo que deja de
    /// tocar, a no estarlo). `touched` son los nombres que cubre, en el
    /// orden en que se ven.
    pub(crate) fn band_touches(&mut self, touched: &[&str]) {
        let Some(band) = &self.band else {
            return;
        };
        self.names = band.base.clone();
        self.names
            .extend(touched.iter().map(|name| name.to_string()));
        if let Some(last) = touched.last() {
            self.anchor = Some(last.to_string());
        }
    }

    /// Se ha soltado el ratón: el rectángulo desaparece y lo marcado se
    /// queda.
    pub(crate) fn band_end(&mut self) {
        self.band = None;
    }
}

/// Pinta el rectángulo de selección: un relleno muy tenue con su borde.
pub(crate) fn paint_band(ui: &egui::Ui, rect: egui::Rect) {
    let color = ui.visuals().selection.bg_fill;
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, color.gamma_multiply(0.25));
    painter.rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0, color),
        egui::StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Mods = Mods {
        ctrl: true,
        shift: false,
    };
    const SHIFT: Mods = Mods {
        ctrl: false,
        shift: true,
    };
    const BOTH: Mods = Mods {
        ctrl: true,
        shift: true,
    };

    fn marked(sel: &Selection) -> Vec<&str> {
        sel.iter().map(String::as_str).collect()
    }

    /// El orden que cuenta es el de la lista a la vista, no el alfabético:
    /// aquí está ordenada por tamaño y las carpetas van primero.
    const SHOWN: &[&str] = &["carpeta", "pequeño.txt", "mediano.log", "grande.iso"];

    #[test]
    fn shift_click_marks_the_range_as_it_is_seen() {
        let mut sel = Selection::default();
        sel.clicked(SHOWN, "pequeño.txt", Mods::NONE);
        sel.clicked(SHOWN, "grande.iso", SHIFT);
        // El rango va del segundo al cuarto de lo que se ve.
        assert_eq!(
            marked(&sel),
            ["grande.iso", "mediano.log", "pequeño.txt"],
            "el rango es el que se ve"
        );
        // Estirarlo otra vez cuenta desde el mismo sitio, no desde el final.
        sel.clicked(SHOWN, "mediano.log", SHIFT);
        assert_eq!(marked(&sel), ["mediano.log", "pequeño.txt"]);
        // Y hacia arriba.
        sel.clicked(SHOWN, "carpeta", SHIFT);
        assert_eq!(marked(&sel), ["carpeta", "pequeño.txt"]);
    }

    #[test]
    fn ctrl_click_adds_and_removes_one_at_a_time() {
        let mut sel = Selection::default();
        sel.clicked(SHOWN, "carpeta", Mods::NONE);
        sel.clicked(SHOWN, "mediano.log", CTRL);
        assert_eq!(marked(&sel), ["carpeta", "mediano.log"]);
        sel.clicked(SHOWN, "carpeta", CTRL);
        assert_eq!(marked(&sel), ["mediano.log"]);
        // Un clic a secas deja solo uno.
        sel.clicked(SHOWN, "grande.iso", Mods::NONE);
        assert_eq!(marked(&sel), ["grande.iso"]);
    }

    #[test]
    fn shift_and_ctrl_add_the_range_to_what_was_marked() {
        let mut sel = Selection::default();
        sel.clicked(SHOWN, "carpeta", Mods::NONE);
        sel.clicked(SHOWN, "mediano.log", CTRL);
        sel.clicked(SHOWN, "grande.iso", BOTH);
        assert_eq!(marked(&sel), ["carpeta", "grande.iso", "mediano.log"]);
    }

    #[test]
    fn shift_without_anything_marked_marks_only_one() {
        let mut sel = Selection::default();
        sel.clicked(SHOWN, "mediano.log", SHIFT);
        assert_eq!(marked(&sel), ["mediano.log"]);
    }

    #[test]
    fn a_range_whose_start_is_filtered_out_marks_only_one() {
        let mut sel = Selection::default();
        sel.clicked(SHOWN, "carpeta", Mods::NONE);
        // El filtro deja fuera «carpeta»: ya no hay desde dónde contar.
        let shown = &["pequeño.txt", "mediano.log"];
        sel.retain(|name| shown.contains(&name));
        sel.clicked(shown, "mediano.log", SHIFT);
        assert_eq!(marked(&sel), ["mediano.log"]);
    }

    #[test]
    fn select_all_and_clear() {
        let mut sel = Selection::default();
        sel.all(SHOWN);
        assert_eq!(sel.len(), 4);
        // Desde el último se puede estirar hacia arriba.
        sel.clicked(SHOWN, "mediano.log", SHIFT);
        assert_eq!(marked(&sel), ["grande.iso", "mediano.log"]);
        sel.clear();
        assert!(sel.is_empty());
        sel.clicked(SHOWN, "grande.iso", SHIFT);
        assert_eq!(marked(&sel), ["grande.iso"]);
    }

    #[test]
    fn the_band_marks_what_it_touches_and_lets_it_go() {
        let mut sel = Selection::default();
        sel.band_start(egui::pos2(10.0, 10.0), Mods::NONE);
        assert!(sel.banding());
        assert_eq!(
            sel.band_rect(egui::pos2(40.0, 50.0)),
            Some(egui::Rect::from_min_max(
                egui::pos2(10.0, 10.0),
                egui::pos2(40.0, 50.0)
            ))
        );
        // Arrastrando hacia arriba el rectángulo también vale.
        assert_eq!(
            sel.band_rect(egui::pos2(0.0, 0.0)),
            Some(egui::Rect::from_min_max(
                egui::pos2(0.0, 0.0),
                egui::pos2(10.0, 10.0)
            ))
        );
        sel.band_touches(&["pequeño.txt", "mediano.log"]);
        assert_eq!(marked(&sel), ["mediano.log", "pequeño.txt"]);
        // Al encogerlo, lo que deja de tocar se desmarca.
        sel.band_touches(&["pequeño.txt"]);
        assert_eq!(marked(&sel), ["pequeño.txt"]);
        sel.band_end();
        assert!(!sel.banding());
        assert_eq!(marked(&sel), ["pequeño.txt"]);
        // Y desde lo último que tocó se estira con Mayús.
        sel.clicked(SHOWN, "grande.iso", SHIFT);
        assert_eq!(marked(&sel), ["grande.iso", "mediano.log", "pequeño.txt"]);
    }

    #[test]
    fn the_band_with_ctrl_adds_to_what_was_marked() {
        let mut sel = Selection::default();
        sel.clicked(SHOWN, "carpeta", Mods::NONE);
        sel.band_start(egui::pos2(0.0, 0.0), CTRL);
        sel.band_touches(&["grande.iso"]);
        assert_eq!(marked(&sel), ["carpeta", "grande.iso"]);
        sel.band_end();
        // Sin Ctrl, el rectángulo empieza de cero.
        sel.band_start(egui::pos2(0.0, 0.0), Mods::NONE);
        sel.band_touches(&["mediano.log"]);
        assert_eq!(marked(&sel), ["mediano.log"]);
    }

    #[test]
    fn right_click_keeps_a_selection_it_is_part_of() {
        let mut sel = Selection::default();
        sel.clicked(SHOWN, "carpeta", Mods::NONE);
        sel.clicked(SHOWN, "mediano.log", CTRL);
        sel.right_clicked("mediano.log");
        assert_eq!(marked(&sel), ["carpeta", "mediano.log"]);
        // Fuera de ella, pasa a ser lo único marcado.
        sel.right_clicked("grande.iso");
        assert_eq!(marked(&sel), ["grande.iso"]);
    }
}
