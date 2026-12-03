//! (Véase `mod.rs`.) Terminal: aviso del zoom y texto atenuado legible.

pub(super) const T: super::Table = &[
    // --- Aviso flotante del zoom -----------------------------------------
    ("Zoom {percent} %", "Zoom {percent}%"),
    ("Zoom 100 % (tamaño normal)", "Zoom 100% (normal size)"),
    // --- Botón del porcentaje, en la barra del terminal -------------------
    ("{pct} %", "{pct}%"),
    (
        "Zoom de esta pestaña: pulsa para volver al 100 %. También se cambia con Ctrl + rueda.",
        "This tab's zoom: click to go back to 100%. You can also change it with Ctrl + wheel.",
    ),
    // --- Pista del menú del botón derecho ---------------------------------
    (
        "Mayús + clic derecho para el menú del terminal",
        "Shift + right click for the terminal menu",
    ),
];
