//! Decodificador de sixel: la DCS `ESC P P1 ; P2 ; P3 q … ESC \`.
//!
//! Lo que entiende de los datos:
//!
//! - `"Pan;Pad;Ph;Pv`: atributos raster, la proporción de cada píxel (alto
//!   entre ancho) y el tamaño declarado de la imagen;
//! - `#Pc`, elegir color, y `#Pc;Pu;Px;Py;Pz`, definirlo (`Pu` 1: HLS, con
//!   el azul en 0°, como en el VT340; 2: RGB, de 0 a 100);
//! - `!Pn c`: el carácter `c` repetido `Pn` veces;
//! - `$`: vuelta al principio de la banda; `-`: banda siguiente;
//! - los caracteres de sixel, de `?` a `~`: seis píxeles en vertical.
//!
//! Cada imagen empieza con su propia paleta (la del VT340 en los 16
//! primeros registros). Un píxel toma el color que tenía su registro al
//! pintarlo. El tamaño es el mayor entre el declarado y lo pintado. Con
//! `P2 = 1` lo que no se pinta es transparente; con otro valor, se pinta
//! con el fondo del terminal (eso lo hace quien la muestra). La proporción
//! de `P1` se ignora, como hacen los terminales de hoy; la de los
//! atributos raster, no.
//!
//! Lo pintado se guarda por bandas de seis filas, y cada banda crece solo
//! hasta donde se ha pintado: lo que se reserva va con lo que llega, nunca
//! con lo que declare la cabecera, y no pasa de los límites.

use image::RgbaImage;

/// Registros de color de cada imagen.
pub const REGISTERS: usize = 1024;

/// Tamaño máximo de una imagen.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Ancho o alto, en píxeles.
    pub side: u32,
    /// Píxeles en total.
    pub pixels: u64,
}

/// Una imagen ya decodificada.
#[derive(Debug)]
pub struct Sixel {
    /// Lo pintado: desde la esquina de arriba a la izquierda hasta el último
    /// píxel pintado (lo demás, transparente).
    pub image: RgbaImage,
    /// Tamaño de la imagen: el declarado o lo pintado, lo que sea mayor.
    pub width: u32,
    pub height: u32,
    /// Lo que no se pinta deja ver lo de debajo (`P2 = 1`).
    pub transparent: bool,
    /// Alto de cada píxel respecto a su ancho (de los atributos raster).
    pub aspect: f32,
}

/// Paleta del VT340 (porcentajes de rojo, verde y azul).
const VT340: [(u8, u8, u8); 16] = [
    (0, 0, 0),
    (20, 20, 80),
    (80, 13, 13),
    (20, 80, 20),
    (80, 20, 80),
    (20, 80, 80),
    (80, 80, 20),
    (53, 53, 53),
    (26, 26, 26),
    (33, 33, 60),
    (60, 26, 26),
    (33, 60, 33),
    (60, 33, 60),
    (33, 60, 60),
    (60, 60, 33),
    (80, 80, 80),
];

/// Un número de los datos: se acota para que no desborde.
const MAX_NUMBER: u32 = 1_000_000;

/// Color opaco, en el orden de bytes de RGBA.
fn rgba(r: u8, g: u8, b: u8) -> u32 {
    u32::from_le_bytes([r, g, b, 255])
}

fn percent(value: u32) -> u8 {
    ((value.min(100) * 255 + 50) / 100) as u8
}

/// HLS del VT340 (el tono 0 es el azul) a RGB.
fn hls(hue: u32, lightness: u32, saturation: u32) -> u32 {
    let h = ((hue % 360 + 240) % 360) as f32;
    let l = lightness.min(100) as f32 / 100.0;
    let s = saturation.min(100) as f32 / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let byte = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    rgba(byte(r), byte(g), byte(b))
}

/// Lo pintado hasta ahora, por bandas de seis filas. Dentro de cada banda,
/// por columnas: el píxel `(x, fila)` está en `x * 6 + fila`; 0 es «sin
/// pintar».
struct Canvas {
    bands: Vec<Vec<u32>>,
    limits: Limits,
    /// Píxeles reservados entre todas las bandas.
    reserved: u64,
    /// Lo pintado: columna y fila siguientes a las últimas con algo.
    width: u32,
    height: u32,
}

impl Canvas {
    /// Pinta `count` columnas seguidas desde `x` en la banda `band` con el
    /// dibujo `bits` (un bit por fila). Lo que no cabe en los límites se
    /// pierde.
    fn put(&mut self, x: u32, band: u32, bits: u8, count: u32, color: u32) {
        let top = band.saturating_mul(6);
        if bits == 0 || top >= self.limits.side || x >= self.limits.side {
            return;
        }
        let mut end = x.saturating_add(count).min(self.limits.side);
        let band = band as usize;
        if self.bands.len() <= band {
            self.bands.resize_with(band + 1, Vec::new);
        }
        let column = &mut self.bands[band];
        let have = (column.len() / 6) as u32;
        if end > have {
            let room = self.limits.pixels.saturating_sub(self.reserved) / 6;
            end = end.min(have + room.min(u32::MAX as u64) as u32);
            if end <= x {
                return;
            }
            if end > have {
                column.resize(end as usize * 6, 0);
                self.reserved += (end - have) as u64 * 6;
            }
        }
        let rows = (self.limits.side - top).min(6);
        for col in x..end {
            let at = col as usize * 6;
            for row in 0..rows {
                if bits & (1 << row) != 0 {
                    column[at + row as usize] = color;
                }
            }
        }
        self.width = self.width.max(end);
        let last = (0..rows)
            .rev()
            .find(|row| bits & (1 << row) != 0)
            .unwrap_or(0);
        self.height = self.height.max(top + last + 1);
    }

    /// Lo pintado, como imagen.
    fn image(&self) -> RgbaImage {
        let mut image = RgbaImage::new(self.width, self.height);
        let raw: &mut [u8] = &mut image;
        let stride = self.width as usize * 4;
        for (band, column) in self.bands.iter().enumerate() {
            for (col, pixels) in column.chunks_exact(6).enumerate() {
                for (row, color) in pixels.iter().enumerate() {
                    let y = band * 6 + row;
                    if *color == 0 || y >= self.height as usize {
                        continue;
                    }
                    let at = y * stride + col * 4;
                    raw[at..at + 4].copy_from_slice(&color.to_le_bytes());
                }
            }
        }
        image
    }
}

/// Los números de `data` desde `at`, separados por `;`, hasta el primer
/// byte que no sea ni cifra ni `;`. Devuelve dónde se ha quedado.
fn numbers(data: &[u8], mut at: usize, out: &mut Vec<u32>) -> usize {
    out.clear();
    let mut current: Option<u32> = None;
    while let Some(&byte) = data.get(at) {
        match byte {
            b'0'..=b'9' => {
                let digit = (byte - b'0') as u32;
                current = Some(
                    current
                        .unwrap_or(0)
                        .saturating_mul(10)
                        .saturating_add(digit)
                        .min(MAX_NUMBER),
                );
            }
            b';' => {
                if out.len() < 8 {
                    out.push(current.take().unwrap_or(0));
                }
                current = None;
            }
            _ => break,
        }
        at += 1;
    }
    if (current.is_some() || data.get(at.wrapping_sub(1)) == Some(&b';')) && out.len() < 8 {
        out.push(current.unwrap_or(0));
    }
    at
}

/// Decodifica una imagen: los parámetros de la DCS (`P1;P2;P3`) y sus
/// datos (lo que va tras la `q`). `None` si no pinta nada.
pub fn decode(params: &[u8], data: &[u8], limits: Limits) -> Option<Sixel> {
    let mut list = vec![];
    numbers(params, 0, &mut list);
    let transparent = list.get(1) == Some(&1);

    let mut palette: Vec<u32> = (0..REGISTERS)
        .map(|i| match VT340.get(i) {
            Some(&(r, g, b)) => rgba(percent(r as u32), percent(g as u32), percent(b as u32)),
            None => rgba(0, 0, 0),
        })
        .collect();
    let mut canvas = Canvas {
        bands: vec![],
        limits,
        reserved: 0,
        width: 0,
        height: 0,
    };
    let mut color = palette[0];
    let (mut x, mut band) = (0u32, 0u32);
    let mut declared = (0u32, 0u32);
    let mut aspect = 1.0f32;
    let mut raster_seen = false;
    let mut at = 0;
    while at < data.len() {
        let byte = data[at];
        at += 1;
        match byte {
            b'"' => {
                at = numbers(data, at, &mut list);
                if !raster_seen {
                    raster_seen = true;
                    let get = |i: usize| list.get(i).copied().unwrap_or(0);
                    let (pan, pad) = (get(0), get(1));
                    if pan > 0 && pad > 0 {
                        aspect = (pan as f32 / pad as f32).clamp(0.1, 10.0);
                    }
                    declared = (get(2).min(limits.side), get(3).min(limits.side));
                }
            }
            b'#' => {
                at = numbers(data, at, &mut list);
                let Some(&register) = list.first() else {
                    continue;
                };
                let register = register as usize % REGISTERS;
                if let [_, kind, a, b, c, ..] = list[..] {
                    palette[register] = match kind {
                        1 => hls(a, b, c),
                        _ => rgba(percent(a), percent(b), percent(c)),
                    };
                }
                color = palette[register];
            }
            b'!' => {
                at = numbers(data, at, &mut list);
                let count = list.first().copied().unwrap_or(1).max(1);
                if let Some(&sixel @ 0x3F..=0x7E) = data.get(at) {
                    at += 1;
                    canvas.put(x, band, sixel - 0x3F, count, color);
                    x = x.saturating_add(count).min(limits.side);
                }
            }
            b'$' => x = 0,
            b'-' => {
                x = 0;
                band = band.saturating_add(1).min(limits.side / 6 + 1);
            }
            0x3F..=0x7E => {
                canvas.put(x, band, byte - 0x3F, 1, color);
                x = x.saturating_add(1).min(limits.side);
            }
            // Espacios, saltos de línea y lo que no se entiende.
            _ => {}
        }
    }
    if canvas.width == 0 || canvas.height == 0 {
        return None;
    }
    // Las bandas pueden ser de anchos muy distintos: lo que se reserva para
    // la imagen entera (el ancho mayor por el alto) tampoco pasa del área
    // máxima.
    let rows = limits.pixels / canvas.width as u64;
    canvas.height = canvas.height.min(rows.min(u32::MAX as u64) as u32).max(1);
    Some(Sixel {
        image: canvas.image(),
        width: canvas.width.max(declared.0),
        height: canvas.height.max(declared.1),
        transparent,
        aspect,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        side: 4096,
        pixels: 4096 * 2048,
    };

    fn pixel(sixel: &Sixel, x: u32, y: u32) -> [u8; 4] {
        sixel.image.get_pixel(x, y).0
    }

    #[test]
    fn img2sixel_output_is_decoded() {
        // `img2sixel` de una imagen de 16×8: rojo a la izquierda, azul a la
        // derecha (los bytes de verdad).
        let data = b"\"1;1;16;8#0;2;97;0;0#1;2;0;0;97#0!8~#1!8~-#0!8B#1!8B";
        let sixel = decode(b"", data, LIMITS).unwrap();
        assert_eq!((sixel.width, sixel.height), (16, 8));
        assert_eq!(sixel.image.dimensions(), (16, 8));
        assert!(!sixel.transparent);
        assert_eq!(sixel.aspect, 1.0);
        assert_eq!(pixel(&sixel, 0, 0), [247, 0, 0, 255]);
        assert_eq!(pixel(&sixel, 15, 7), [0, 0, 247, 255]);
        assert_eq!(pixel(&sixel, 7, 5), [247, 0, 0, 255]);
        assert_eq!(pixel(&sixel, 8, 6), [0, 0, 247, 255]);
    }

    #[test]
    fn chafa_output_with_repeats_and_many_colors() {
        // `chafa -f sixel` de la misma imagen, con su paleta de 115 colores
        // (recortada a los que usa) y la anchura declarada mayor que lo
        // pintado.
        let data = b"\"1;1;16;6#0;2;0;0;100#111;2;100;0;0#114;2;0;0;100#0!16?$#111!6~$#114!6?!6~-";
        let sixel = decode(b"0;0;0", data, LIMITS).unwrap();
        assert_eq!((sixel.width, sixel.height), (16, 6));
        // Lo pintado llega hasta la columna 12; el resto es fondo.
        assert_eq!(sixel.image.dimensions(), (12, 6));
        assert_eq!(pixel(&sixel, 0, 0), [255, 0, 0, 255]);
        assert_eq!(pixel(&sixel, 5, 5), [255, 0, 0, 255]);
        assert_eq!(pixel(&sixel, 6, 0), [0, 0, 255, 255]);
        assert_eq!(pixel(&sixel, 11, 3), [0, 0, 255, 255]);
    }

    #[test]
    fn transparency_aspect_and_hls() {
        // P2 = 1: lo no pintado se ve a través. Atributos 2:1. HLS: 0° es
        // azul, 120° rojo, 240° verde.
        let data = b"\"2;1#1;1;0;50;100#2;1;120;50;100#3;1;240;50;100#1A#2A#3A";
        let sixel = decode(b"0;1", data, LIMITS).unwrap();
        assert!(sixel.transparent);
        assert_eq!(sixel.aspect, 2.0);
        // `A` es el bit 1: la segunda fila.
        assert_eq!((sixel.width, sixel.height), (3, 2));
        assert_eq!(pixel(&sixel, 0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(&sixel, 0, 1), [0, 0, 255, 255]);
        assert_eq!(pixel(&sixel, 1, 1), [255, 0, 0, 255]);
        assert_eq!(pixel(&sixel, 2, 1), [0, 255, 0, 255]);
        // Sin definir: la paleta del VT340 (el 2 es rojo).
        let sixel = decode(b"", b"#2~", LIMITS).unwrap();
        assert_eq!(pixel(&sixel, 0, 0), [204, 33, 33, 255]);
    }

    #[test]
    fn nothing_painted_is_no_image() {
        // timg empieza con una DCS vacía; y repeticiones sin bits.
        assert!(decode(b"", b"", LIMITS).is_none());
        assert!(decode(b"", b"\"1;1;100;100#0!50?-?", LIMITS).is_none());
    }

    #[test]
    fn malformed_data_is_survived() {
        for data in [
            &b"#"[..],
            b"#;;;;;;;;;;;;;;;;;~",
            b"!~",
            b"!99999999999999999999~",
            b"\"",
            b"#99999999;2;300;-1;5~",
            b"\x00\x01 \r\n~~~ \x7f-$$--",
            b"!5\x1b~",
        ] {
            let _ = decode(b"9;9;9;9;9", data, LIMITS);
        }
        // El registro se toma módulo 1024.
        let sixel = decode(b"", b"#1025;2;0;100;0#1~", LIMITS).unwrap();
        assert_eq!(pixel(&sixel, 0, 0), [0, 255, 0, 255]);
    }

    #[test]
    fn huge_images_stay_within_the_limits() {
        let limits = Limits {
            side: 64,
            pixels: 64 * 32,
        };
        // Muy ancha: se recorta en el lado máximo.
        let sixel = decode(b"", b"!100000~", limits).unwrap();
        assert_eq!(sixel.image.dimensions(), (64, 6));
        // Muy alta: se recorta en el área máxima.
        let tall = b"!64~-".repeat(100);
        let sixel = decode(b"", &tall, limits).unwrap();
        assert!(sixel.image.width() as u64 * sixel.image.height() as u64 <= 64 * 32);
        // Una banda ancha y muchas estrechas: la imagen entera, también.
        let ragged = [&b"!64~"[..], &b"-~".repeat(100)].concat();
        let sixel = decode(b"", &ragged, limits).unwrap();
        assert!(sixel.image.width() as u64 * sixel.image.height() as u64 <= 64 * 32);
        // Una cabecera que declara un tamaño enorme no reserva nada por sí
        // sola, y el tamaño se queda en los límites.
        let sixel = decode(b"", b"\"1;1;99999;99999~", limits).unwrap();
        assert_eq!(sixel.image.dimensions(), (1, 6));
        assert_eq!((sixel.width, sixel.height), (64, 64));
    }
}
