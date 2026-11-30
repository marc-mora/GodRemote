//! Las imágenes de iTerm2: la OSC `ESC ] 1337 ; File = clave=valor;… : base64 BEL`.
//!
//! Solo se atienden las que van dentro del texto (`inline=1`). Las demás son
//! ficheros que el servidor quiere dejar en este equipo: no se guarda nada.

use base64::Engine as _;

/// Ancho o alto pedido.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dim {
    /// El de la imagen.
    Auto,
    Cells(f32),
    Pixels(f32),
    /// Del ancho o el alto del terminal.
    Percent(f32),
}

/// Una OSC 1337 `File=`.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    /// `inline=1`: se muestra; si no, es un fichero para descargar.
    pub inline: bool,
    pub width: Dim,
    pub height: Dim,
    /// `preserveAspectRatio` (de fábrica, sí).
    pub preserve: bool,
    /// `doNotMoveCursor=1`.
    pub stay: bool,
    /// El fichero, ya sin base64.
    pub data: Vec<u8>,
}

fn dim(value: &str) -> Dim {
    let value = value.trim();
    let number = |text: &str| {
        text.trim()
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite() && *n > 0.0)
    };
    if let Some(n) = value.strip_suffix("px").and_then(number) {
        Dim::Pixels(n)
    } else if let Some(n) = value.strip_suffix('%').and_then(number) {
        Dim::Percent(n.min(100.0))
    } else if let Some(n) = number(value) {
        Dim::Cells(n)
    } else {
        Dim::Auto
    }
}

/// Lee lo que va tras `1337;File=`.
pub fn parse(rest: &[u8]) -> Result<File, String> {
    let colon = rest
        .iter()
        .position(|b| *b == b':')
        .ok_or_else(|| "missing ':'".to_string())?;
    let (args, data) = (&rest[..colon], &rest[colon + 1..]);
    let mut file = File {
        inline: false,
        width: Dim::Auto,
        height: Dim::Auto,
        preserve: true,
        stay: false,
        data: vec![],
    };
    for pair in String::from_utf8_lossy(args).split(';') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        match key.trim() {
            "inline" => file.inline = value.trim() == "1",
            "width" => file.width = dim(value),
            "height" => file.height = dim(value),
            "preserveAspectRatio" => file.preserve = value.trim() != "0",
            "doNotMoveCursor" => file.stay = value.trim() == "1",
            // `name` y `size` no hacen falta para mostrarla.
            _ => {}
        }
    }
    if !file.inline {
        return Ok(file);
    }
    let engine = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    );
    let clean: Vec<u8> = data
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    file.data = engine.decode(&clean).map_err(|e| format!("base64: {e}"))?;
    if file.data.is_empty() {
        return Err("no data".into());
    }
    Ok(file)
}

/// Lo que ocupa, en celdas, una imagen de `pixels` con la celda `cell` (en
/// píxeles) en un terminal de `term` columnas y filas.
pub fn cells(file: &File, pixels: (u32, u32), cell: (f32, f32), term: (u16, u16)) -> (f32, f32) {
    let (iw, ih) = (pixels.0.max(1) as f32, pixels.1.max(1) as f32);
    let room = (term.0 as f32 * cell.0, term.1 as f32 * cell.1);
    let want = |dim: Dim, cell: f32, room: f32| match dim {
        Dim::Auto => None,
        Dim::Cells(n) => Some(n * cell),
        Dim::Pixels(n) => Some(n),
        Dim::Percent(p) => Some(room * p / 100.0),
    };
    let (w, h) = match (
        want(file.width, cell.0, room.0),
        want(file.height, cell.1, room.1),
    ) {
        (None, None) => {
            // Como iTerm2: una imagen más ancha que el terminal se reduce.
            let scale = (room.0 / iw).min(1.0);
            (iw * scale, ih * scale)
        }
        (Some(w), None) if file.preserve => (w, ih * w / iw),
        (None, Some(h)) if file.preserve => (iw * h / ih, h),
        (Some(w), None) => (w, ih),
        (None, Some(h)) => (iw, h),
        (Some(w), Some(h)) if file.preserve => {
            let scale = (w / iw).min(h / ih);
            (iw * scale, ih * scale)
        }
        (Some(w), Some(h)) => (w, h),
    };
    (w / cell.0, h / cell.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(data: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(data)
    }

    #[test]
    fn arguments_are_read() {
        let text = format!(
            "name={};size=3;width=10;height=50%;preserveAspectRatio=0;inline=1:{}",
            b64(b"foto.png"),
            b64(b"abc")
        );
        let file = parse(text.as_bytes()).unwrap();
        assert!(file.inline && !file.preserve && !file.stay);
        assert_eq!(
            (file.width, file.height),
            (Dim::Cells(10.0), Dim::Percent(50.0))
        );
        assert_eq!(file.data, b"abc");
        // Lo que no se entiende es «auto»; sin `inline=1`, ni se decodifica.
        let file = parse(b"width=auto;height=12px;doNotMoveCursor=1:!!!").unwrap();
        assert!(!file.inline && file.data.is_empty());
        assert_eq!((file.width, file.height), (Dim::Auto, Dim::Pixels(12.0)));
        assert!(parse(b"inline=1:!!!").is_err());
        assert!(parse(b"inline=1").is_err());
        assert!(parse(b"inline=1:").is_err());
    }

    #[test]
    fn sizes_in_cells_pixels_percent_and_auto() {
        let file = |w, h, preserve| File {
            inline: true,
            width: w,
            height: h,
            preserve,
            stay: false,
            data: vec![],
        };
        let cell = (10.0, 20.0);
        let term = (80, 24);
        // 200×100 píxeles: 20×5 celdas tal cual.
        assert_eq!(
            cells(&file(Dim::Auto, Dim::Auto, true), (200, 100), cell, term),
            (20.0, 5.0)
        );
        // Más ancha que el terminal (800 px): se reduce.
        assert_eq!(
            cells(&file(Dim::Auto, Dim::Auto, true), (1600, 400), cell, term),
            (80.0, 10.0)
        );
        // Solo el ancho: el alto, por la proporción.
        assert_eq!(
            cells(
                &file(Dim::Cells(40.0), Dim::Auto, true),
                (200, 100),
                cell,
                term
            ),
            (40.0, 10.0)
        );
        // En píxeles y en porcentaje, encajada sin deformar…
        assert_eq!(
            cells(
                &file(Dim::Pixels(100.0), Dim::Percent(50.0), true),
                (200, 100),
                cell,
                term
            ),
            (10.0, 2.5)
        );
        // …o deformada.
        assert_eq!(
            cells(
                &file(Dim::Pixels(100.0), Dim::Percent(50.0), false),
                (200, 100),
                cell,
                term
            ),
            (10.0, 12.0)
        );
    }
}
