//! (Véase `mod.rs`.) Modo presentación.

pub(super) const T: super::Table = &[
    // --- Cómo se pone y se quita --------------------------------------------
    ("🕶 Modo presentación", "🕶 Presentation mode"),
    ("Modo presentación", "Presentation mode"),
    (
        "Modo presentación: tapar nombres, usuarios y direcciones",
        "Presentation mode: hide names, users and addresses",
    ),
    (
        "poner o quitar el modo presentación",
        "turning presentation mode on and off",
    ),
    (
        "🕶 Modo presentación puesto: los nombres de los equipos, los usuarios y las direcciones \
         salen tapados",
        "🕶 Presentation mode on: host names, users and addresses are hidden",
    ),
    (
        "Modo presentación quitado: se vuelven a ver los nombres de verdad",
        "Presentation mode off: the real names are shown again",
    ),
    // --- El aviso de la barra de estado -------------------------------------
    (
        "Los nombres de los equipos, los usuarios y las direcciones salen tapados en toda la \
         aplicación. No cambia lo que se conecta, ni lo que se copia, ni lo que se guarda en un \
         fichero.\n\nPulsa para quitarlo",
        "Host names, users and addresses are hidden everywhere in the application. What is \
         connected to, what is copied and what is written to a file do not change.\n\nClick to \
         turn it off",
    ),
    // --- El apartado de los ajustes -----------------------------------------
    (
        "Tapar los nombres de los equipos, los usuarios y las direcciones",
        "Hide host names, users and addresses",
    ),
    (
        "Para compartir la pantalla en una reunión, grabar un vídeo o pedir ayuda: en toda la \
         aplicación salen «equipo-1», «usuario-1» y direcciones como 10.0.0.1, siempre las mismas \
         para el mismo equipo. Las notas de los equipos no se enseñan.",
        "For sharing your screen in a meeting, recording a video or asking for help: everywhere \
         in the application you get \"host-1\", \"user-1\" and addresses like 10.0.0.1, always \
         the same ones for the same host. Host notes are not shown.",
    ),
    (
        "Solo cambia lo que se ve. Se conecta siempre con los datos de verdad, y tampoco cambian \
         lo que se copia al portapapeles, el registro de las sesiones, el informe de diagnóstico \
         ni lo que escribe el terminal: lo que el servidor saca por pantalla lo escribe él.",
        "Only what you see changes. Connections always use the real data, and neither what is \
         copied to the clipboard, nor the session log, nor the diagnostics report, nor what the \
         terminal prints change: whatever the server puts on screen is written by the server.",
    ),
    (
        "Se pone y se quita con {atajo}, desde la paleta de órdenes y pulsando su aviso en la \
         barra de estado.",
        "Turn it on and off with {atajo}, from the command palette, or by clicking its notice in \
         the status bar.",
    ),
    (
        "Se pone y se quita desde la paleta de órdenes («🕶 Modo presentación»); en ⚙ Ajustes → \
         Teclado se le puede poner un atajo.",
        "Turn it on and off from the command palette (\"🕶 Presentation mode\"); you can give it \
         a shortcut in ⚙ Settings → Keyboard.",
    ),
];
