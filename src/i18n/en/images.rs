//! (Véase `mod.rs`.) Imágenes en el terminal (sixel, kitty, iTerm2).

pub(super) const T: super::Table = &[
    // --- Ajustes ------------------------------------------------------------
    ("Terminal: imágenes", "Terminal: images"),
    (
        "Mostrar imágenes en el terminal (sixel, kitty, iTerm2)",
        "Show images in the terminal (sixel, kitty, iTerm2)",
    ),
    (
        "Los programas del servidor o de la shell local (chafa, img2sixel, timg, kitten icat, \
         imgcat…) pueden mostrar imágenes dentro del terminal. Desactivado, se descartan y el \
         terminal no anuncia que entiende sixel",
        "Programs on the server or in the local shell (chafa, img2sixel, timg, kitten icat, \
         imgcat…) can show images inside the terminal. When off, they are discarded and the \
         terminal doesn't announce sixel support",
    ),
    (
        "Con el botón derecho sobre una imagen se puede copiar o guardar. Dentro de tmux, sixel \
         funciona solo (tmux 3.4 o posterior); kitty e iTerm2 necesitan «set -g \
         allow-passthrough on» en ~/.tmux.conf.",
        "Right-click an image to copy or save it. Inside tmux, sixel works on its own (tmux 3.4 \
         or later); kitty and iTerm2 need \"set -g allow-passthrough on\" in ~/.tmux.conf.",
    ),
    ("imagenes terminal", "terminal images"),
    // --- Menú del botón derecho -----------------------------------------------
    ("Copiar imagen", "Copy image"),
    ("Guardar imagen…", "Save image…"),
    (
        "La imagen aún se está preparando",
        "The image is still being prepared",
    ),
    (
        "Imagen copiada al portapapeles",
        "Image copied to the clipboard",
    ),
    ("Guardar imagen", "Save image"),
    ("imagen.png", "image.png"),
    ("Imagen PNG", "PNG image"),
    ("Imagen guardada en {path}", "Image saved to {path}"),
    (
        "No se pudo guardar la imagen: {e}",
        "Could not save the image: {e}",
    ),
    // --- Avisos -----------------------------------------------------------------
    (
        "No se ha podido mostrar una imagen: {error}",
        "Could not show an image: {error}",
    ),
    (
        "Se ha descartado una imagen demasiado grande",
        "An image that was too large was discarded",
    ),
    (
        "El servidor ha intentado enviar un fichero (iTerm2): GodRemote no lo guarda",
        "The server tried to send a file (iTerm2): GodRemote doesn't save it",
    ),
];
