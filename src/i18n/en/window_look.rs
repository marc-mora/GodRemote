//! (Véase `mod.rs`.) Aspecto: barra de título integrada, barra de pestañas y pulido visual.

pub(super) const T: super::Table = &[
    // Barra de pestañas (src/ui/tab_strip.rs)
    (
        "Ver las pestañas de la derecha",
        "Show the tabs on the right",
    ),
    (
        "Ver las pestañas de la izquierda",
        "Show the tabs on the left",
    ),
    ("Todas las pestañas", "All tabs"),
    // Barra de título integrada (src/ui/titlebar.rs)
    ("Minimizar", "Minimize"),
    ("Maximizar", "Maximize"),
    ("Restaurar", "Restore"),
    ("Cerrar", "Close"),
    ("Barra de título integrada", "Integrated title bar"),
    (
        "Sin la barra de título del sistema: minimizar, maximizar y cerrar van en la barra \
         de arriba de GodRemote, que también sirve para mover la ventana (con doble clic, \
         la maximiza). Los bordes y las esquinas la redimensionan.",
        "Without the system title bar: minimize, maximize and close go in GodRemote's top \
         bar, which also moves the window (double-click to maximize it). The edges and \
         corners resize it.",
    ),
];
