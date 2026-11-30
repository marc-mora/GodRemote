//! (Véase `mod.rs`.) RDP: distribución de teclado, Ctrl+Alt+Supr y subida de ficheros.

pub(super) const T: super::Table = &[
    // --- Distribuciones de teclado (rdp/keyboard.rs) ---
    ("Inglés (EE. UU.)", "English (US)"),
    ("Español (España)", "Spanish (Spain)"),
    ("Español (Latinoamérica)", "Spanish (Latin America)"),
    ("Inglés (Reino Unido)", "English (UK)"),
    ("Francés (Francia)", "French (France)"),
    ("Alemán (Alemania)", "German (Germany)"),
    ("Italiano", "Italian"),
    ("Portugués (Portugal)", "Portuguese (Portugal)"),
    ("Portugués (Brasil)", "Portuguese (Brazil)"),
    (
        "otra ({klid}; el texto irá como Unicode)",
        "other ({klid}; text is sent as Unicode)",
    ),
    // --- La elección en los ajustes y en la ficha (ui/desktop_view/keyboard.rs) ---
    ("La de este equipo: {layout}", "This computer's: {layout}"),
    (
        "La de este equipo (no se ha podido averiguar: {layout})",
        "This computer's (couldn't be detected: {layout})",
    ),
    ("La de este equipo", "This computer's"),
    (
        "Distribución de teclado para RDP:",
        "Keyboard layout for RDP:",
    ),
    (
        "La que se anuncia al equipo remoto al conectar con el cliente integrado: con ella \
         se teclea el texto. De fábrica, la de este equipo. Cada equipo puede tener la suya \
         en su ficha («Teclado»).",
        "The layout announced to the remote host when connecting with the built-in client: \
         text is typed with it. By default, this computer's. Each host can have its own in its \
         settings (“Keyboard”).",
    ),
    ("Teclado", "Keyboard"),
    ("La de los ajustes", "Same as Settings"),
    (
        "Distribución de teclado que se anuncia a este equipo, en lugar de la de ⚙ Ajustes. Si \
         en el equipo remoto sale otra cosa de lo que tecleas, elige aquí la que use su sesión.",
        "Keyboard layout announced to this host, instead of the one in ⚙ Settings. If the \
         remote host shows something other than what you type, pick here the layout its \
         session uses.",
    ),
    // --- Cabecera del escritorio remoto ---
    (
        "Dentro de la sesión, también con Ctrl+Alt+Fin (como en el cliente de Windows).",
        "Inside the session, Ctrl+Alt+End sends it too (as in the Windows client).",
    ),
    (
        "Distribución de teclado anunciada al equipo remoto: {name}. Se cambia en ⚙ \
         Ajustes o en la ficha del equipo.",
        "Keyboard layout announced to the remote host: {name}. Change it in ⚙ Settings or in \
         the host's settings.",
    ),
    // --- Ficheros por el portapapeles (rdp_client/clipboard.rs) ---
    (
        "El portapapeles del equipo remoto aún no está listo: vuelve a intentarlo en \
         unos segundos",
        "The remote clipboard isn't ready yet: try again in a few seconds",
    ),
];
