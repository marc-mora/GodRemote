//! Pruebas con flujos de bytes reales (lo que escriben chafa, img2sixel y
//! timg, guardado en `flujos/`) y con secuencias construidas aquí: sixel,
//! kitty e iTerm2 en un terminal conectado a una shell de mentira.

use std::io::Write as _;
use std::time::{Duration, Instant};

use base64::Engine as _;
use tokio::sync::mpsc;

use super::super::{SCROLLBACK, TermBackend, TermCmd, TermEvent};
use super::*;

/// `chafa -f sixel` de una imagen de 16×8 (roja y azul) con celdas de
/// 10×20 píxeles; `img2sixel` de la misma y de `rose:` de ImageMagick
/// (70×46, muchos colores); `chafa -f kitty`, `chafa -f iterm` (un TIFF),
/// `chafa --passthrough tmux` y `timg -pk` (un PNG).
const CHAFA_SIXEL: &[u8] = include_bytes!("flujos/chafa-sixel.bin");
const IMG2SIXEL: &[u8] = include_bytes!("flujos/img2sixel.bin");
const IMG2SIXEL_ROSE: &[u8] = include_bytes!("flujos/img2sixel-rose.bin");
const CHAFA_KITTY: &[u8] = include_bytes!("flujos/chafa-kitty.bin");
const CHAFA_ITERM: &[u8] = include_bytes!("flujos/chafa-iterm.bin");
const CHAFA_SIXEL_TMUX: &[u8] = include_bytes!("flujos/chafa-sixel-tmux.bin");
const TIMG_KITTY: &[u8] = include_bytes!("flujos/timg-kitty.bin");

/// Un terminal conectado a una shell de mentira, con celdas de 10×20
/// píxeles y las imágenes activadas (sin depender del ajuste global).
struct Fake {
    view: TerminalView,
    sent: mpsc::UnboundedReceiver<TermCmd>,
    events: std::sync::mpsc::Sender<TermEvent>,
}

impl Fake {
    fn new(cols: u16, rows: u16) -> Self {
        let (cmd, sent) = mpsc::unbounded_channel();
        let (events, receiver) = std::sync::mpsc::channel();
        let mut view = TerminalView::new(TermBackend {
            cmd,
            events: receiver,
        });
        view.extras.images_on = Some(true);
        events.send(TermEvent::Connected(None)).unwrap();
        view.poll();
        view.resize(cols, rows);
        view.set_cell_pixels(10.0, 20.0);
        let mut fake = Fake { view, sent, events };
        fake.sent();
        fake
    }

    fn feed(&mut self, data: &[u8]) {
        self.events.send(TermEvent::Data(data.to_vec())).unwrap();
        self.view.poll();
    }

    fn trickle(&mut self, data: &[u8]) {
        for byte in data {
            self.feed(&[*byte]);
        }
    }

    fn sent(&mut self) -> Vec<Vec<u8>> {
        let mut out = vec![];
        while let Ok(cmd) = self.sent.try_recv() {
            if let TermCmd::Input(bytes) = cmd {
                out.push(bytes);
            }
        }
        out
    }

    fn cursor(&self) -> (u16, u16) {
        self.view.parser.screen().cursor_position()
    }

    fn images(&self) -> Vec<ImageInfo> {
        self.view.images()
    }

    /// Espera a que se decodifique todo lo pendiente.
    fn wait_ready(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.view.poll();
            if !self.view.extras.images.tick() {
                self.view.poll();
                return;
            }
            assert!(Instant::now() < deadline, "las imágenes no terminan");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn infos(&mut self) -> Vec<String> {
        self.view.take_infos()
    }
}

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

fn encoded(width: u32, height: u32, color: [u8; 4], format: ImageFormat) -> Vec<u8> {
    let image = RgbaImage::from_pixel(width, height, image::Rgba(color));
    let mut out = Cursor::new(vec![]);
    if format == ImageFormat::Jpeg {
        image::DynamicImage::ImageRgba8(image)
            .into_rgb8()
            .write_to(&mut out, format)
            .unwrap();
    } else {
        image.write_to(&mut out, format).unwrap();
    }
    out.into_inner()
}

fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    encoded(width, height, color, ImageFormat::Png)
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn kitty(control: &str, payload: &[u8]) -> Vec<u8> {
    if payload.is_empty() {
        format!("\x1b_G{control}\x1b\\").into_bytes()
    } else {
        format!("\x1b_G{control};{}\x1b\\", b64(payload)).into_bytes()
    }
}

fn iterm(args: &str, file: &[u8]) -> Vec<u8> {
    format!("\x1b]1337;File={args}:{}\x07", b64(file)).into_bytes()
}

/// Un sixel de `width` × `6 × bands` píxeles de un color; `params` va
/// tras `ESC P` (`"0;1"`: transparente).
fn sixel(params: &str, width: u32, bands: u32) -> Vec<u8> {
    let mut out = format!("\x1bP{params}q\"1;1;{width};{}#1;2;100;0;0", bands * 6);
    for _ in 0..bands {
        out.push_str(&format!("#1!{width}~-"));
    }
    out.push_str("\x1b\\");
    out.into_bytes()
}

/// Un PNG que dice en su cabecera medir `width` × `height` (y nada más).
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut ihdr = b"IHDR".to_vec();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut crc = flate2::Crc::new();
    crc.update(&ihdr);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend_from_slice(&13u32.to_be_bytes());
    out.extend_from_slice(&ihdr);
    out.extend_from_slice(&crc.sum().to_be_bytes());
    out
}

#[test]
fn sixel_from_real_tools_moves_the_cursor_below() {
    let mut t = Fake::new(80, 24);
    t.feed(b"ab\r\n");
    // img2sixel: 16×8 píxeles, 1,6 × 0,4 celdas: la línea de debajo.
    t.feed(IMG2SIXEL);
    let images = t.images();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].protocol, Protocol::Sixel);
    assert_eq!((images[0].screen_row, images[0].col), (1, 0));
    assert_eq!(images[0].cells, (1.6, 0.4));
    assert_eq!(images[0].pixels, (16, 8));
    assert!(images[0].ready);
    assert_eq!(t.cursor(), (2, 0));
    // chafa: 20×18, y sus modos (`?80l`, `?8452l`) son los de fábrica.
    t.feed(CHAFA_SIXEL);
    assert_eq!(t.images()[1].screen_row, 2);
    assert_eq!(t.cursor(), (3, 0));
    // La rosa (70×46): tres filas.
    t.feed(IMG2SIXEL_ROSE);
    let rose = &t.images()[2];
    assert_eq!((rose.screen_row, rose.pixels), (3, (70, 46)));
    assert_eq!(t.cursor(), (6, 0));
    assert_eq!(t.view.exported(2).unwrap().dimensions(), (70, 46));
    // El texto sigue donde debe.
    t.feed(b"fin");
    assert!(t.view.contents().starts_with("ab\n"));
    assert_eq!(t.view.parser.screen().contents_between(6, 0, 6, 3), "fin");
    // Lo mismo llegando de byte en byte.
    let mut u = Fake::new(80, 24);
    u.feed(b"ab\r\n");
    u.trickle(IMG2SIXEL);
    u.trickle(CHAFA_SIXEL);
    u.trickle(IMG2SIXEL_ROSE);
    assert_eq!(u.images(), t.images());
    assert_eq!(u.cursor(), (6, 0));
    assert_eq!(u.view.exported(2), t.view.exported(2));
}

#[test]
fn sixel_cursor_modes() {
    let mut t = Fake::new(80, 24);
    // `?8452h`: a la derecha de la última fila (25×50 px: 3×3 celdas).
    t.feed(b"\x1b[2;5H\x1b[?8452h");
    // Ocho bandas enteras y dos filas más: 50 píxeles.
    let block = format!("\x1bPq\"1;1;25;50{}#1!25B\x1b\\", "#1!25~-".repeat(8));
    t.feed(block.as_bytes());
    assert_eq!(t.images()[0].cells, (2.5, 2.5));
    assert_eq!((t.images()[0].screen_row, t.images()[0].col), (1, 4));
    assert_eq!(t.cursor(), (3, 7));
    // `?80h` (DECSDM): en la esquina de la pantalla, sin mover el cursor.
    t.feed(b"\x1b[?8452l\x1b[?80h");
    t.feed(&sixel("0;1", 10, 1));
    let corner = t.images().last().cloned().unwrap();
    assert_eq!((corner.screen_row, corner.col), (0, 0));
    assert_eq!(t.cursor(), (3, 7));
    // `ESC c` lo deja todo como de fábrica.
    t.feed(b"\x1bc\x1b[3;3H");
    assert!(t.images().is_empty());
    t.feed(&sixel("", 10, 1));
    assert_eq!(t.images()[0].screen_row, 2);
    assert_eq!(t.cursor(), (3, 0));
}

#[test]
fn images_scroll_with_the_text_and_fall_off_the_history() {
    let mut t = Fake::new(20, 5);
    // 40 píxeles de alto: dos filas; al final de la pantalla, sube con
    // lo que se desplaza.
    t.feed(b"\x1b[5;1H");
    t.feed(&sixel("", 20, 7));
    let image = &t.images()[0];
    assert_eq!(image.cells, (2.0, 2.1));
    // Tres filas: la imagen empezó en la última y ha subido dos.
    assert_eq!(image.screen_row, 1);
    assert_eq!(t.cursor(), (4, 0));
    t.feed(&b"linea\r\n".repeat(10));
    assert_eq!(t.images()[0].screen_row, -9);
    // Mirando el historial, se ve donde le toca.
    let view = t.view.cell_view();
    let row = (view.top as i64 - 9) as u64;
    t.view.parser.screen_mut().set_scrollback(9);
    assert_eq!(t.view.cell_view().visible(row), Some(0));
    t.view.parser.screen_mut().set_scrollback(0);
    // Cuando se cae del historial, se olvida.
    t.feed(&b"x\r\n".repeat(SCROLLBACK + 10));
    assert!(t.images().is_empty());
}

#[test]
fn erasing_its_cells_removes_the_image() {
    let mut t = Fake::new(20, 10);
    t.feed(b"\x1b[2;1H");
    t.feed(&sixel("", 30, 6));
    // Filas 1 y 2 (36 píxeles), tres columnas.
    assert_eq!(t.images().len(), 1);
    // Borrar una de sus filas, o lo de debajo, no basta.
    t.feed(b"\x1b[2;1H\x1b[2K\x1b[5;1H\x1b[J\x1b[3;10H\x1b[K");
    assert_eq!(t.images().len(), 1);
    // Desde arriba hasta debajo de ella, sí (`CSI 1 J`).
    t.feed(b"\x1b[4;1H\x1b[1J");
    assert!(t.images().is_empty());
    // `clear` (`CSI H CSI 2 J`), también.
    t.feed(b"\x1b[3;1H");
    t.feed(&sixel("", 30, 6));
    t.feed(b"\x1b[H\x1b[2J");
    assert!(t.images().is_empty());
    // Una que tiene parte en el historial (Ctrl+L de bash): se va la parte
    // visible, y con ella la imagen.
    t.feed(b"\x1b[10;1H");
    t.feed(&sixel("", 30, 10));
    t.feed(&b"\r\n".repeat(7));
    assert_eq!(t.images()[0].screen_row, -1);
    t.feed(b"\x1b[H\x1b[2J");
    assert!(t.images().is_empty());
    // «Limpiar historial» se lleva las del historial, no las de la pantalla.
    t.feed(&sixel("", 30, 3));
    t.feed(&b"\r\n".repeat(20));
    t.feed(&sixel("", 30, 3));
    assert_eq!(t.images().len(), 2);
    t.view.clear_history();
    let left = t.images();
    assert_eq!(left.len(), 1);
    assert!(left[0].screen_row >= 0);
    // Texto encima de una imagen no la quita.
    t.feed(b"\x1b[H");
    t.feed(&sixel("", 30, 3));
    t.feed(b"\x1b[Hencima");
    assert_eq!(t.images().len(), 2);
}

#[test]
fn the_alternate_screen_has_its_own_images() {
    let mut t = Fake::new(40, 10);
    t.feed(&sixel("", 10, 1));
    // vim o less: la pantalla alternativa empieza vacía.
    t.feed(b"\x1b[?1049h");
    t.feed(&sixel("", 10, 1));
    let images = t.images();
    assert_eq!(images.len(), 2);
    assert!(!images[0].alternate && images[1].alternate);
    // Al salir, la suya se va y la de la normal sigue.
    t.feed(b"\x1b[?1049l");
    let images = t.images();
    assert_eq!(images.len(), 1);
    assert!(!images[0].alternate);
    // `ESC c`: nada, tampoco lo guardado de kitty.
    t.feed(&kitty("a=t,f=24,s=1,v=1,i=8,q=2", &[1, 2, 3]));
    assert_eq!(t.view.extras.images.stored_count(), 1);
    t.feed(b"\x1bc");
    assert!(t.images().is_empty());
    assert_eq!(t.view.extras.images.stored_count(), 0);
}

#[test]
fn a_new_opaque_image_replaces_the_one_it_covers() {
    let mut t = Fake::new(40, 10);
    // Fotogramas de un vídeo: en el mismo sitio, uno tras otro.
    for _ in 0..20 {
        t.feed(b"\x1b[H");
        t.feed(&sixel("", 30, 4));
    }
    assert_eq!(t.images().len(), 1);
    // Una transparente encima no tapa nada; una más pequeña, tampoco.
    t.feed(b"\x1b[H");
    t.feed(&sixel("0;1", 30, 4));
    t.feed(b"\x1b[H");
    t.feed(&sixel("", 10, 1));
    assert_eq!(t.images().len(), 3);
    // Una de iTerm2 del mismo tamaño, sí.
    t.feed(b"\x1b[H");
    t.feed(&iterm("inline=1", &png(30, 24, [0, 255, 0, 255])));
    t.feed(b"\x1b[H");
    t.feed(&iterm("inline=1", &png(30, 24, [0, 0, 255, 255])));
    t.wait_ready();
    let images = t.images();
    assert_eq!(
        images
            .iter()
            .filter(|i| i.protocol == Protocol::Iterm)
            .count(),
        1
    );
}

#[test]
fn a_new_font_size_keeps_the_cells() {
    let mut t = Fake::new(80, 24);
    t.feed(CHAFA_SIXEL);
    assert_eq!(t.images()[0].cells, (2.0, 0.9));
    // A+: celdas el doble de grandes. La que ya estaba conserva sus
    // celdas; la nueva ocupa la mitad.
    t.view.set_cell_pixels(20.0, 40.0);
    t.feed(CHAFA_SIXEL);
    let images = t.images();
    assert_eq!(images[0].cells, (2.0, 0.9));
    assert_eq!(images[1].cells, (1.0, 0.45));
}

#[test]
fn kitty_streams_from_chafa_and_timg() {
    let mut t = Fake::new(80, 24);
    // chafa: RGBA en crudo, en trozos, en 2×1 celdas, y un salto de línea
    // detrás (el cursor queda a la derecha de la última fila).
    t.feed(CHAFA_KITTY);
    t.wait_ready();
    let images = t.images();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].protocol, Protocol::Kitty);
    assert_eq!((images[0].cells, images[0].pixels), ((2.0, 1.0), (20, 20)));
    assert_eq!(t.cursor(), (1, 0));
    assert!(t.sent().is_empty());
    // timg: un PNG con `q=2` (no se contesta), tras preguntar `CSI 5 n`.
    t.feed(TIMG_KITTY);
    t.wait_ready();
    let images = t.images();
    assert_eq!(images.len(), 2);
    assert_eq!((images[1].cells, images[1].pixels), ((1.6, 0.4), (16, 8)));
    assert_eq!(images[1].kitty_id, Some(2_256_581_633));
    assert_eq!(t.sent(), [b"\x1b[0n".to_vec()]);
    let pixels = t.view.exported(1).unwrap();
    assert_eq!(pixels.get_pixel(0, 0).0, [255, 0, 0, 255]);
    assert_eq!(pixels.get_pixel(15, 7).0, [0, 0, 255, 255]);
    // Lo mismo de byte en byte.
    let mut u = Fake::new(80, 24);
    u.trickle(CHAFA_KITTY);
    u.trickle(TIMG_KITTY);
    u.wait_ready();
    assert_eq!(u.images(), t.images());
}

#[test]
fn kitty_transmits_places_answers_and_deletes() {
    let mut t = Fake::new(80, 24);
    // RGB en crudo (4×2 rojo): contesta OK y el cursor sigue a la derecha.
    let red: Vec<u8> = [255, 0, 0].repeat(8);
    t.feed(&kitty("a=T,f=24,s=4,v=2,i=1", &red));
    assert_eq!(t.sent(), [b"\x1b_Gi=1;OK\x1b\\".to_vec()]);
    assert_eq!(t.cursor(), (0, 1));
    // RGBA comprimido y en trozos, con `q=1`: sin respuesta si va bien.
    let blue: Vec<u8> = [0, 0, 255, 255].repeat(100 * 20);
    let text = b64(&zlib(&blue));
    let (first, rest) = text.split_at(text.len() / 2);
    t.feed(format!("\x1b_Ga=T,f=32,o=z,s=100,v=20,i=2,q=1,m=1;{first}\x1b\\").as_bytes());
    t.feed(format!("\x1b_Gm=0;{rest}\x1b\\").as_bytes());
    t.wait_ready();
    assert!(t.sent().is_empty());
    let images = t.images();
    assert_eq!(images.len(), 2);
    assert_eq!(images[1].cells, (10.0, 1.0));
    assert_eq!(
        t.view.exported(1).unwrap().get_pixel(50, 10).0,
        [0, 0, 255, 255]
    );
    assert_eq!(t.cursor(), (0, 11));
    // Transmitir sin mostrar, y mostrar después en 5×2 celdas; la misma
    // colocación (`p=7`) otra vez se mueve; con `C=1`, el cursor se queda.
    t.feed(b"\r\n");
    t.feed(&kitty("a=t,f=100,i=3", &png(8, 8, [0, 255, 0, 255])));
    assert_eq!(t.sent(), [b"\x1b_Gi=3;OK\x1b\\".to_vec()]);
    assert_eq!(t.images().len(), 2);
    t.feed(&kitty("a=p,i=3,c=5,r=2,q=2", &[]));
    assert_eq!(t.images()[2].cells, (5.0, 2.0));
    assert_eq!(t.cursor(), (2, 5));
    t.feed(&kitty("a=p,i=3,p=7,c=1,q=2", &[]));
    t.feed(&kitty("a=p,i=3,p=7,c=2,C=1", &[]));
    assert_eq!(t.sent(), [b"\x1b_Gi=3,p=7;OK\x1b\\".to_vec()]);
    let with_p: Vec<_> = t
        .images()
        .into_iter()
        .filter(|i| i.kitty_id == Some(3))
        .collect();
    assert_eq!(with_p.len(), 2);
    assert_eq!(t.cursor(), (2, 6));
    // Una que no existe.
    t.feed(&kitty("a=p,i=99", &[]));
    assert_eq!(
        t.sent(),
        [b"\x1b_Gi=99;ENOENT:no such image\x1b\\".to_vec()]
    );
    // Consultar: contesta y no guarda nada.
    t.feed(&kitty("i=31,s=1,v=1,a=q,t=d,f=24", &[0, 0, 0]));
    assert_eq!(t.sent(), [b"\x1b_Gi=31;OK\x1b\\".to_vec()]);
    assert_eq!(t.images().len(), 4);
    // Con número y sin identificador: se le asigna uno.
    t.feed(&kitty("a=t,f=24,s=1,v=1,I=5", &[0, 0, 0]));
    let reply = String::from_utf8(t.sent().concat()).unwrap();
    assert!(
        reply.starts_with("\x1b_Gi=") && reply.ends_with(",I=5;OK\x1b\\"),
        "{reply}"
    );
    t.feed(&kitty("a=p,I=5,q=2", &[]));
    assert_eq!(t.images().len(), 5);
    // Borrar las de una imagen (`d=i`) deja la imagen; `d=I`, no.
    t.feed(&kitty("a=d,d=i,i=3", &[]));
    assert_eq!(t.images().len(), 3);
    t.feed(&kitty("a=p,i=3,q=2", &[]));
    assert_eq!(t.images().len(), 4);
    t.feed(&kitty("a=d,d=I,i=3", &[]));
    t.feed(&kitty("a=p,i=3", &[]));
    assert_eq!(t.sent(), [b"\x1b_Gi=3;ENOENT:no such image\x1b\\".to_vec()]);
    // Por celda: la primera imagen está en la fila 1, columna 1.
    t.feed(&kitty("a=d,d=p,x=1,y=1", &[]));
    assert!(t.images().iter().all(|i| i.kitty_id != Some(1)));
    // Todas las de la pantalla.
    t.feed(&kitty("a=d", &[]));
    assert!(t.images().is_empty());
    // Animación: no.
    t.feed(&kitty("a=f,i=2", &[]));
    assert!(
        String::from_utf8(t.sent().concat())
            .unwrap()
            .contains("ENOTSUPPORTED")
    );
}

#[test]
fn kitty_refuses_files_and_bad_or_hostile_data() {
    let mut t = Fake::new(80, 24);
    // Un fichero de este equipo: ni se mira.
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("secreto.png");
    std::fs::write(&secret, png(4, 4, [9, 9, 9, 255])).unwrap();
    for medium in ["f", "t", "s"] {
        let path = secret.display().to_string();
        t.feed(&kitty(
            &format!("a=T,f=100,t={medium},i=4"),
            path.as_bytes(),
        ));
        let reply = String::from_utf8(t.sent().concat()).unwrap();
        assert!(reply.starts_with("\x1b_Gi=4;EPERM:"), "{reply}");
    }
    assert!(secret.exists());
    assert!(t.images().is_empty());
    // Datos que no cuadran con el tamaño.
    t.feed(&kitty("a=T,f=24,s=4,v=4,i=5", &[0; 10]));
    assert!(
        String::from_utf8(t.sent().concat())
            .unwrap()
            .contains("ENODATA")
    );
    // Una cabecera de PNG que dice medir 100 000 × 100 000: no se decodifica.
    t.feed(&kitty("a=T,f=100,i=6", &png_header(100_000, 100_000)));
    let reply = String::from_utf8(t.sent().concat()).unwrap();
    assert!(reply.starts_with("\x1b_Gi=6;EBADPNG:"), "{reply}");
    // Tamaños en crudo disparatados.
    t.feed(&kitty("a=T,f=32,s=100000,v=100000,i=7", &[0; 4]));
    assert!(
        String::from_utf8(t.sent().concat())
            .unwrap()
            .contains("EFBIG")
    );
    assert!(t.images().is_empty());
    // Una bomba de descompresión: 10×10 que se descomprime en 50 MB. Se
    // corta al pasar de lo esperado, y la imagen no se muestra.
    let bomb = zlib(&vec![0u8; 50 * 1024 * 1024]);
    assert!(bomb.len() < 100_000);
    t.feed(&kitty("a=T,f=32,o=z,s=10,v=10,i=8,q=2", &bomb));
    // Y un PNG comprimido que crece sin fin.
    t.feed(&kitty("a=T,f=100,o=z,i=9", &bomb));
    assert!(
        String::from_utf8(t.sent().concat())
            .unwrap()
            .contains("EBADPNG")
    );
    t.wait_ready();
    assert!(t.images().is_empty());
    assert!(
        t.infos()
            .iter()
            .any(|i| i.contains("No se ha podido mostrar"))
    );
    // Un trozo disparatado (lo ha descartado el troceado): la transmisión
    // en curso falla con su error.
    t.feed(b"\x1b_Ga=T,f=24,s=1,v=1,i=10,m=1;AAAA\x1b\\");
    t.view.image_too_long(&Kind::Apc(b'G'));
    assert_eq!(
        t.view.parser.callbacks_mut().replies.concat(),
        b"\x1b_Gi=10;EFBIG:image data is too large\x1b\\".to_vec()
    );
}

#[test]
fn iterm_images_in_png_jpeg_and_tiff() {
    let mut t = Fake::new(80, 24);
    // PNG de 40×20: 4×1 celdas, cursor a su derecha.
    t.feed(&iterm("inline=1", &png(40, 20, [255, 0, 0, 255])));
    t.wait_ready();
    let images = t.images();
    assert_eq!(images[0].protocol, Protocol::Iterm);
    assert_eq!(images[0].cells, (4.0, 1.0));
    assert_eq!(t.cursor(), (0, 4));
    // JPEG de 100×50 a 5 columnas: 1,25 filas (el cursor baja una).
    t.feed(b"\r\n");
    t.feed(&iterm(
        "name=Zm90by5qcGc=;size=999;width=5;inline=1",
        &encoded(100, 50, [0, 128, 255, 255], ImageFormat::Jpeg),
    ));
    t.wait_ready();
    assert_eq!(t.images()[1].cells, (5.0, 1.25));
    assert_eq!(t.cursor(), (2, 5));
    // Porcentaje y celdas, deformada.
    t.feed(b"\r\n");
    t.feed(&iterm(
        "inline=1;width=50%;height=2;preserveAspectRatio=0",
        &png(10, 10, [0, 0, 0, 255]),
    ));
    assert_eq!(t.images()[2].cells, (40.0, 2.0));
    // chafa manda TIFF.
    t.feed(b"\r\n");
    t.feed(CHAFA_ITERM);
    t.wait_ready();
    let tiff = t.images()[3].clone();
    assert_eq!((tiff.cells, tiff.ready), ((2.0, 1.0), true));
    let mut u = Fake::new(80, 24);
    u.trickle(CHAFA_ITERM);
    u.wait_ready();
    assert_eq!(u.images()[0].cells, (2.0, 1.0));
    // Un fichero para descargar: no se guarda nada; se avisa una vez.
    t.infos();
    let before = t.images().len();
    for _ in 0..3 {
        t.feed(&iterm("name=eC5zaA==;inline=0", b"#!/bin/sh\nrm -rf /\n"));
    }
    assert_eq!(t.images().len(), before);
    let infos = t.infos();
    assert_eq!(infos.len(), 1);
    assert!(infos[0].contains("no lo guarda"));
    // Mal formadas o con cabeceras gigantes: se descartan.
    t.feed(b"\x1b]1337;File=inline=1:!!!!\x07");
    t.feed(&iterm("inline=1", &png_header(50_000, 50_000)));
    t.feed(&iterm("inline=1", b"esto no es una imagen"));
    assert_eq!(t.images().len(), before);
    // Otras órdenes de iTerm2 no hacen nada.
    t.feed(b"\x1b]1337;SetMark\x07\x1b]1337;CursorShape=1\x07ok");
    assert_eq!(t.images().len(), before);
    assert!(t.view.contents().contains("ok"));
}

#[test]
fn big_images_are_reduced_and_split_sequences_survive() {
    let mut t = Fake::new(80, 24);
    // 5000×1000: ocupa el ancho del terminal (800×160 píxeles) y se guarda
    // reducida al doble de eso.
    t.feed(&iterm("inline=1", &png(5000, 1000, [10, 20, 30, 255])));
    t.wait_ready();
    let image = &t.images()[0];
    assert_eq!(image.pixels, (5000, 1000));
    assert_eq!(image.cells, (80.0, 8.0));
    let stored = t.view.extras.images.placements[0].picture.pixels().unwrap();
    assert_eq!(stored.dimensions(), (1600, 320));
    // Guardada para mostrarla después (kitty `a=t`), sin saber cuánto se
    // verá: solo los límites (4096 de lado).
    t.feed(&kitty(
        "a=t,f=100,i=1,q=2",
        &png(5000, 1000, [10, 20, 30, 255]),
    ));
    t.wait_ready();
    let stored = t
        .view
        .extras
        .images
        .kitty
        .find(1, 0)
        .unwrap()
        .picture
        .clone();
    assert_eq!(stored.pixels().unwrap().dimensions(), (4096, 819));
    // Secuencias cortadas o abortadas con CAN no se comen lo que sigue.
    let mut u = Fake::new(80, 24);
    u.feed(b"\x1bPq#0;2;100;0;0#0!5\x18uno ");
    u.feed("\x1b_Ga=T,f=24,s=1,v=1;AA\x1adós ".as_bytes());
    u.feed(b"\x1b]1337;File=inline=1:AAAA\x18tres");
    assert!(u.images().is_empty());
    assert_eq!(u.view.contents().trim_end(), "uno dós tres");
}

#[test]
fn many_or_huge_images_stay_within_the_limits() {
    let mut t = Fake::new(80, 24);
    // 20 imágenes de 1024×1024 (4 MiB cada una): se sueltan las antiguas.
    let zeros = zlib(&vec![0u8; 1024 * 1024 * 4]);
    for i in 0..20 {
        t.feed(&kitty(
            &format!("a=T,f=32,o=z,s=1024,v=1024,q=2,i={}", 100 + i),
            &zeros,
        ));
        assert!(t.view.extras.images.memory() <= BUDGET);
    }
    t.wait_ready();
    assert!(t.view.extras.images.memory() <= BUDGET);
    assert!(t.images().len() < 20);
    // Muchas pequeñas (transparentes: no se tapan): como mucho las que caben.
    let mut u = Fake::new(80, 24);
    for _ in 0..MAX_PLACEMENTS + 50 {
        u.feed(b"\x1b[H");
        u.feed(&sixel("0;1", 2, 1));
    }
    assert_eq!(u.images().len(), MAX_PLACEMENTS);
    // Muchas guardadas sin mostrar.
    for i in 0..kitty::MAX_STORED + 10 {
        u.feed(&kitty(
            &format!("a=t,f=24,s=1,v=1,q=2,i={}", i + 1),
            &[0, 0, 0],
        ));
    }
    assert_eq!(u.view.extras.images.stored_count(), kitty::MAX_STORED);
    // Un sixel que dice medir 99 999 × 99 999 y pinta una fila muy ancha.
    let mut v = Fake::new(80, 24);
    v.feed(b"\x1bPq\"1;1;99999;99999#1;2;100;0;0#1!99999~\x1b\\");
    let image = &v.images()[0];
    assert_eq!(image.pixels.0, MAX_SIDE);
    assert!(image.cells.0 <= 500.0 && image.cells.1 <= 300.0);
    assert!(v.view.extras.images.memory() <= MAX_SIDE as usize * 6 * 4);
}

#[test]
fn answers_tell_tools_about_images() {
    let mut t = Fake::new(80, 24);
    t.feed(b"\x1b[14t\x1b[16t\x1b[18t");
    assert_eq!(
        t.sent(),
        [
            b"\x1b[4;480;800t".to_vec(),
            b"\x1b[6;20;10t".to_vec(),
            b"\x1b[8;24;80t".to_vec()
        ]
    );
    t.feed(b"\x1b[?1;1;0S\x1b[?2;1;0S\x1b[?2;4;0S\x1b[?3;1;0S\x1b[?1;9;0S");
    assert_eq!(
        t.sent(),
        [
            b"\x1b[?1;0;1024S".to_vec(),
            b"\x1b[?2;0;800;480S".to_vec(),
            b"\x1b[?2;0;4096;4096S".to_vec(),
            b"\x1b[?3;1;0S".to_vec(),
            b"\x1b[?1;2;0S".to_vec(),
        ]
    );
    // Sin imágenes, XTSMGRAPHICS falla (y DA1 no dice sixel: véase
    // `status_reports_are_answered`).
    t.view.extras.images_on = Some(false);
    t.feed(b"\x1b[?1;1;0S\x1b[?2;1;0S");
    assert_eq!(
        t.sent(),
        [b"\x1b[?1;3;0S".to_vec(), b"\x1b[?2;3;0S".to_vec()]
    );
}

#[test]
fn tmux_passthrough_is_unwrapped() {
    let mut t = Fake::new(80, 24);
    // `chafa -f sixel --passthrough tmux`.
    t.feed(CHAFA_SIXEL_TMUX);
    assert_eq!(t.images().len(), 1);
    assert_eq!(t.images()[0].protocol, Protocol::Sixel);
    assert_eq!(t.cursor(), (1, 0));
    // kitty e iTerm2 dentro del paso de tmux, con los ESC duplicados.
    let wrap = |inner: &[u8]| {
        let mut out = b"\x1bPtmux;".to_vec();
        for byte in inner {
            if *byte == 0x1b {
                out.push(0x1b);
            }
            out.push(*byte);
        }
        out.extend_from_slice(b"\x1b\\");
        out
    };
    t.feed(&wrap(&kitty("a=T,f=24,s=1,v=1,i=4", &[1, 2, 3])));
    assert_eq!(t.sent(), [b"\x1b_Gi=4;OK\x1b\\".to_vec()]);
    t.feed(&wrap(&iterm("inline=1", &png(10, 20, [0, 0, 0, 255]))));
    t.wait_ready();
    let protocols: Vec<Protocol> = t.images().iter().map(|i| i.protocol).collect();
    assert_eq!(
        protocols,
        [Protocol::Sixel, Protocol::Kitty, Protocol::Iterm]
    );
    // Lo que no es una imagen, dentro del paso, no llega a la pantalla.
    t.feed(&wrap(b"\x1b[2J\x1b]52;c;aG9sYQ==\x07texto"));
    assert!(t.view.take_clipboard().is_none());
    assert!(!t.view.contents().contains("texto"));
    assert_eq!(t.images().len(), 3);
}

#[test]
fn with_the_setting_off_everything_is_discarded() {
    let mut t = Fake::new(80, 24);
    t.view.extras.images_on = Some(false);
    t.feed(IMG2SIXEL);
    t.feed(&kitty("a=T,f=24,s=1,v=1,i=4", &[1, 2, 3]));
    t.feed(&iterm("inline=1", &png(10, 20, [0, 0, 0, 255])));
    t.feed(b"texto");
    assert!(t.images().is_empty());
    assert!(t.sent().is_empty());
    // Ni el cursor se ha movido.
    assert_eq!(t.view.contents().trim_end(), "texto");
    // Al volver a activarlo, las que lleguen se ven; al quitarlo, las que
    // se veían se sueltan.
    t.view.extras.images_on = Some(true);
    t.feed(IMG2SIXEL);
    assert_eq!(t.images().len(), 1);
    t.view.extras.images_on = Some(false);
    t.view.poll();
    assert!(t.images().is_empty());
}

#[test]
fn recordings_keep_the_images() {
    let dir = tempfile::tempdir().unwrap();
    let mut t = Fake::new(80, 24);
    let path = t.view.start_cast(dir.path(), "imagenes").unwrap();
    t.feed(b"antes\r\n");
    t.feed(IMG2SIXEL);
    t.feed(CHAFA_KITTY);
    t.feed(&iterm("inline=1", &png(10, 20, [0, 0, 0, 255])));
    t.feed(&kitty("a=q,i=31,s=1,v=1,f=24", &[0, 0, 0]));
    t.feed(b"despues");
    t.wait_ready();
    assert_eq!(t.images().len(), 3);
    t.view.stop_cast();
    let recorded = std::fs::read_to_string(&path).unwrap();
    assert!(recorded.contains("\\u001bPq"));
    assert!(recorded.contains("\\u001b_Ga=T"));
    assert!(recorded.contains("\\u001b]1337;File="));
    // Al reproducirla, se ven en el mismo sitio, y no se contesta nada.
    let cast = crate::cast::Cast::load(&path).unwrap();
    let mut copy = TerminalView::viewer(cast.cols, cast.rows);
    copy.extras.images_on = Some(true);
    copy.set_cell_pixels(10.0, 20.0);
    let mut player = crate::cast::Player::new(cast);
    player.seek(f64::MAX);
    player.drain(usize::MAX, |step| match step {
        crate::cast::Step::Output(bytes) => copy.viewer_feed(bytes),
        crate::cast::Step::Resize(cols, rows) => copy.viewer_resize(cols, rows),
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    while copy.extras.images.tick() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(copy.images(), t.images());
    assert_eq!(copy.contents(), t.view.contents());
    assert!(copy.parser.callbacks().replies.is_empty());
}

#[test]
fn copy_and_save_give_the_image_as_shown() {
    let mut t = Fake::new(80, 24);
    // Un sixel opaco que declara 20×12 y pinta 10×6: lo demás, el fondo.
    t.feed(b"\x1bPq\"1;1;20;12#1;2;0;100;0#1!10~\x1b\\");
    let image = t.view.exported(0).unwrap();
    assert_eq!(image.dimensions(), (20, 12));
    assert_eq!(image.get_pixel(0, 0).0, [0, 255, 0, 255]);
    assert_eq!(image.get_pixel(19, 11).0, [0, 0, 0, 255]);
    // kitty recortado (`x`, `y`, `w`, `h`).
    let mut quad = RgbaImage::new(4, 4);
    for (x, y, pixel) in quad.enumerate_pixels_mut() {
        *pixel = image::Rgba([x as u8 * 60, y as u8 * 60, 0, 255]);
    }
    t.feed(&kitty(
        "a=T,f=32,s=4,v=4,x=2,y=1,w=2,h=3,q=2",
        quad.as_raw(),
    ));
    t.wait_ready();
    let crop = t.view.exported(1).unwrap();
    assert_eq!(crop.dimensions(), (2, 3));
    assert_eq!(crop.get_pixel(0, 0).0, [120, 60, 0, 255]);
    // Guardar en PNG.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recorte");
    assert_eq!(
        save_png(&crop, &path).unwrap(),
        dir.path().join("recorte.png")
    );
    let back = image::open(dir.path().join("recorte.png"))
        .unwrap()
        .into_rgba8();
    assert_eq!(back, crop);
    // Para el portapapeles.
    let color = color_image(&crop);
    assert_eq!(color.size, [2, 3]);
    // El menú del botón derecho encuentra la imagen bajo el puntero: el
    // sixel está en la fila 0 (20×12 píxeles: 2×0,6 celdas de 10×20).
    let grid = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 480.0));
    let cell = Vec2::new(10.0, 20.0);
    let serial = t.view.extras.images.placements[0].serial;
    assert_eq!(
        t.view
            .image_at(Pos2::new(15.0, 5.0), Pos2::ZERO, cell, grid),
        Some(serial)
    );
    assert_eq!(
        t.view
            .image_at(Pos2::new(15.0, 15.0), Pos2::ZERO, cell, grid),
        None
    );
}

#[test]
fn textures_are_uploaded_once_and_freed_with_the_image() {
    let ctx = egui::Context::default();
    let mut t = Fake::new(80, 24);
    let frame = |view: &mut TerminalView| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| view.ui(ui));
        output.textures_delta.clear();
    };
    frame(&mut t.view);
    let textures = || ctx.tex_manager().read().num_allocated();
    let base = textures();
    t.feed(IMG2SIXEL);
    t.feed(&iterm("inline=1", &png(10, 20, [0, 0, 0, 255])));
    t.wait_ready();
    frame(&mut t.view);
    frame(&mut t.view);
    assert_eq!(textures(), base + 2);
    // Desplazar no sube nada más.
    t.feed(&b"\r\n".repeat(5));
    frame(&mut t.view);
    assert_eq!(textures(), base + 2);
    // Al borrarlas, sus texturas se liberan.
    t.feed(b"\x1b[H\x1b[2J");
    frame(&mut t.view);
    assert!(t.images().is_empty());
    assert_eq!(textures(), base);
    // Y al cerrar el terminal.
    t.feed(IMG2SIXEL);
    frame(&mut t.view);
    assert_eq!(textures(), base + 1);
    drop(t);
    assert_eq!(textures(), base);
}
