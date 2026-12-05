//! El puntero que pide el servidor RDP.
//!
//! El servidor manda la forma del puntero fuera de la imagen (los «Pointer
//! Update»: escondido, el de siempre, o un mapa de bits), y es el cliente
//! quien lo dibuja. Aquí esos avisos se traducen a
//! [`DesktopEvent::Cursor`](crate::desktop::DesktopEvent) para que la pestaña
//! del escritorio remoto ponga ese puntero y solo ese: si el puntero remoto
//! se dibujara dentro de la imagen, encima se vería además el del ordenador.
//!
//! La posición que manda el servidor (`SetPosition`) no se usa: el puntero
//! del ordenador lo mueve el usuario, y seguirla sería quitárselo de las
//! manos.

use std::sync::Arc;

use ironrdp_graphics::pointer::DecodedPointer;

use crate::desktop::{CursorFrame, CursorImage, CursorShape, DesktopCursor, DesktopEvent};

/// Lado máximo de la imagen de un puntero: lo más grande que se puede
/// negociar en RDP (`UP_TO_384X384_PIXELS`). Lo que pase de ahí no se usa
/// (el mapa de bits llega de la red: no hay que fiarse de su tamaño).
const MAX_SIDE: u32 = 384;

/// Punteros que caben en la memoria de los que ya se han visto (el servidor
/// los reutiliza por su número de hueco).
const CACHE: usize = 32;

/// Y cuántos bytes de imagen como mucho entre todos: el tamaño lo elige el
/// servidor, y 32 punteros del mayor tamaño que se puede negociar
/// (384×384) ocuparían demasiado.
const CACHE_BYTES: usize = 2 * 1024 * 1024;

/// El puntero que pide el servidor, sin repetir avisos iguales.
#[derive(Default)]
pub struct RemotePointer {
    /// Lo último que se le dijo a la interfaz.
    last: Option<DesktopCursor>,
    /// Mapas de bits ya traducidos: así el mismo puntero de siempre vuelve
    /// a la interfaz como el mismo (y no rehace su textura).
    seen: Vec<(Arc<DecodedPointer>, DesktopCursor)>,
}

impl RemotePointer {
    /// El aviso para la interfaz, si el puntero ha cambiado.
    pub fn shape(&mut self, shape: CursorShape) -> Option<DesktopEvent> {
        self.changed(DesktopCursor::Shape(shape))
    }

    /// Lo mismo con un mapa de bits del servidor. Si no se puede usar, se
    /// queda la flecha de siempre (nunca sin puntero).
    pub fn bitmap(&mut self, pointer: &Arc<DecodedPointer>) -> Option<DesktopEvent> {
        if let Some((_, cursor)) = self.seen.iter().find(|(p, _)| Arc::ptr_eq(p, pointer)) {
            let cursor = cursor.clone();
            return self.changed(cursor);
        }
        let cursor = match image(pointer) {
            Some(image) => DesktopCursor::Image(Arc::from(vec![CursorFrame {
                image: Arc::new(image),
                delay_ms: 0,
            }])),
            // Un puntero de ancho o alto cero es como lo manda IronRDP
            // cuando no hay nada que dibujar.
            None if pointer.width == 0 || pointer.height == 0 => {
                DesktopCursor::Shape(CursorShape::Hidden)
            }
            None => DesktopCursor::Shape(CursorShape::Default),
        };
        self.seen.push((Arc::clone(pointer), cursor.clone()));
        while self.seen.len() > CACHE || self.bytes() > CACHE_BYTES {
            if self.seen.len() < 2 {
                break;
            }
            self.seen.remove(0);
        }
        self.changed(cursor)
    }

    /// Bytes de imagen guardados en la memoria de punteros.
    fn bytes(&self) -> usize {
        self.seen
            .iter()
            .map(|(_, cursor)| match cursor {
                DesktopCursor::Image(frames) => {
                    frames.iter().map(|f| f.image.rgba.len()).sum::<usize>()
                }
                DesktopCursor::Shape(_) => 0,
            })
            .sum()
    }

    fn changed(&mut self, cursor: DesktopCursor) -> Option<DesktopEvent> {
        if self.last.as_ref() == Some(&cursor) {
            return None;
        }
        self.last = Some(cursor.clone());
        Some(DesktopEvent::Cursor(cursor))
    }
}

/// La imagen de un puntero del servidor, con el alfa ya multiplicado (como
/// la quiere [`CursorImage`]). `None` si no se puede usar.
fn image(pointer: &DecodedPointer) -> Option<CursorImage> {
    let (width, height) = (u32::from(pointer.width), u32::from(pointer.height));
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return None;
    }
    // IronRDP lo entrega sin multiplicar por el alfa, cuatro bytes por
    // píxel; si no cuadra, no es un puntero que se pueda pintar.
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if pointer.bitmap_data.len() != expected {
        return None;
    }
    let mut rgba = Vec::with_capacity(expected);
    for pixel in pointer.bitmap_data.chunks_exact(4) {
        let alpha = u32::from(pixel[3]);
        let mul = |v: u8| ((u32::from(v) * alpha + 127) / 255) as u8;
        rgba.extend_from_slice(&[mul(pixel[0]), mul(pixel[1]), mul(pixel[2]), pixel[3]]);
    }
    Some(CursorImage {
        width,
        height,
        hot_x: u32::from(pointer.hotspot_x).min(width - 1),
        hot_y: u32::from(pointer.hotspot_y).min(height - 1),
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(width: u16, height: u16, data: Vec<u8>) -> Arc<DecodedPointer> {
        Arc::new(DecodedPointer {
            width,
            height,
            hotspot_x: 1,
            hotspot_y: 99,
            bitmap_data: data,
        })
    }

    fn cursor(event: Option<DesktopEvent>) -> DesktopCursor {
        match event {
            Some(DesktopEvent::Cursor(cursor)) => cursor,
            _ => panic!("se esperaba un aviso de puntero"),
        }
    }

    #[test]
    fn a_bitmap_becomes_an_image_with_premultiplied_alpha() {
        let mut pointer = RemotePointer::default();
        // Dos píxeles: uno rojo opaco y otro a medias.
        let bits = decoded(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 128]);
        let DesktopCursor::Image(frames) = cursor(pointer.bitmap(&bits)) else {
            panic!("se esperaba una imagen");
        };
        assert_eq!(frames.len(), 1);
        let image = &frames[0].image;
        assert_eq!((image.width, image.height), (2, 1));
        // El punto caliente se acota al tamaño de la imagen.
        assert_eq!((image.hot_x, image.hot_y), (1, 0));
        assert_eq!(&image.rgba[..4], &[255, 0, 0, 255]);
        assert_eq!(&image.rgba[4..7], &[0, 0, 128]);
        assert_eq!(image.rgba[7], 128);
    }

    #[test]
    fn the_same_pointer_is_not_announced_twice() {
        let mut pointer = RemotePointer::default();
        let bits = decoded(1, 1, vec![1, 2, 3, 255]);
        assert!(pointer.bitmap(&bits).is_some());
        assert!(pointer.bitmap(&bits).is_none(), "el mismo, otra vez");
        assert!(pointer.shape(CursorShape::Default).is_some());
        assert!(pointer.shape(CursorShape::Default).is_none());
        assert!(pointer.shape(CursorShape::Hidden).is_some());
        // Y al volver al mapa de bits, el mismo de antes (no otro igual):
        // así la interfaz no rehace su textura.
        let again = cursor(pointer.bitmap(&bits));
        let DesktopCursor::Image(frames) = &again else {
            panic!("se esperaba una imagen");
        };
        assert_eq!(frames.len(), 1);
    }

    #[test]
    fn a_pointer_that_cannot_be_used_leaves_a_pointer() {
        let mut pointer = RemotePointer::default();
        // Sin nada que dibujar: escondido (es como IronRDP dice «invisible»).
        let invisible = decoded(0, 0, vec![]);
        assert_eq!(
            cursor(pointer.bitmap(&invisible)),
            DesktopCursor::Shape(CursorShape::Hidden)
        );
        // Dice traer más de lo que trae: la flecha de siempre.
        let short = decoded(4, 4, vec![0; 16]);
        assert_eq!(
            cursor(pointer.bitmap(&short)),
            DesktopCursor::Shape(CursorShape::Default)
        );
        // Más grande de lo que se puede negociar: igual (y, al ser ya lo
        // que había, no hace falta volver a avisar).
        let huge = decoded(1024, 1, vec![0; 1024 * 4]);
        assert!(pointer.bitmap(&huge).is_none());
        assert_eq!(
            pointer.last,
            Some(DesktopCursor::Shape(CursorShape::Default))
        );
    }

    /// La memoria de punteros no crece sin freno.
    #[test]
    fn the_cache_is_bounded() {
        let mut pointer = RemotePointer::default();
        for n in 0..(CACHE as u8 + 10) {
            let bits = decoded(1, 1, vec![n, n, n, 255]);
            assert!(pointer.bitmap(&bits).is_some());
        }
        assert_eq!(pointer.seen.len(), CACHE);
    }

    /// Ni en bytes, aunque el servidor mande punteros enormes (el tamaño lo
    /// elige él: no hay que fiarse).
    #[test]
    fn the_cache_is_bounded_in_bytes_too() {
        let mut pointer = RemotePointer::default();
        for n in 0..(CACHE as u8 + 10) {
            let side = 300;
            let mut data = vec![255; side * side * 4];
            data[0] = n;
            let bits = decoded(side as u16, side as u16, data);
            assert!(pointer.bitmap(&bits).is_some());
        }
        assert!(pointer.seen.len() < CACHE, "{}", pointer.seen.len());
        assert!(pointer.bytes() <= CACHE_BYTES, "{}", pointer.bytes());
    }
}
