//! (Véase `mod.rs`.) Pestañas desacoplables en ventanas propias.

pub(super) const T: super::Table = &[
    // Ventanas sueltas (src/ui/detach.rs)
    (
        "Este sistema no deja abrir más ventanas: las pestañas no se pueden desacoplar",
        "This system cannot open more windows: tabs cannot be detached",
    ),
    (
        "La pantalla del servidor X va siempre en la ventana principal. Para que cada \
         aplicación tenga su propia ventana, elige «cada una en su ventana» en los ajustes, \
         en «Aplicaciones gráficas (X11)».",
        "The X server screen always stays in the main window. To give each application its \
         own window, choose “each in its own window” under “Graphical applications (X11)” in \
         Settings.",
    ),
    ("Desacoplar en una ventana", "Detach into a window"),
    (
        "Lleva la pestaña a una ventana propia, con la misma conexión",
        "Moves the tab to a window of its own, keeping the same connection",
    ),
    ("Volver a la ventana principal", "Back to the main window"),
    (
        "Desacoplar la pestaña en una ventana",
        "Detach the tab into a window",
    ),
    ("Acción", "Action"),
    (
        "Todas las pestañas van en su propia ventana.",
        "All tabs are in windows of their own.",
    ),
    ("Ir a su ventana", "Go to its window"),
    (
        "Suéltala para abrirla en su propia ventana",
        "Drop it to open it in a window of its own",
    ),
    (
        "⬅ Volver a la ventana principal",
        "⬅ Back to the main window",
    ),
    (
        "Devuelve esta pestaña a la barra de pestañas de la ventana principal, sin reconectar",
        "Puts this tab back in the main window's tab bar, without reconnecting",
    ),
    // Lista de todas las pestañas (src/ui/tab_strip.rs)
    (
        "{pestana} (en otra ventana)",
        "{pestana} (in another window)",
    ),
    (
        "Va en su propia ventana: al pulsarla, se trae al frente",
        "It is in a window of its own: click to bring it to the front",
    ),
];
