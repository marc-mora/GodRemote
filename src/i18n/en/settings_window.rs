//! (Véase `mod.rs`.) Ventana de ajustes por categorías, con buscador, y «Acerca de» dentro.

pub(super) const T: super::Table = &[
    // Categorías.
    ("General", "General"),
    ("Apariencia", "Appearance"),
    ("Resaltado y enlaces", "Highlighting and links"),
    ("Teclado y ratón", "Keyboard and mouse"),
    ("Conexiones", "Connections"),
    ("Escritorio remoto y X11", "Remote desktop and X11"),
    ("Ficheros y registros", "Files and logs"),
    ("Baúl y seguridad", "Vault and security"),
    ("Barra del servidor", "Server info bar"),
    ("Sincronización y copias", "Sync and backups"),
    // Lo que lleva cada una (al pasar el ratón).
    (
        "Idioma, arranque, confirmaciones, versiones nuevas y enlaces ssh://",
        "Language, startup, confirmations, new versions and ssh:// links",
    ),
    (
        "Temas y letra, barra de título, pestañas y árbol de equipos",
        "Themes and font, title bar, tabs and host tree",
    ),
    (
        "Shell de los terminales locales, portapapeles del servidor, marcas de las \
         órdenes e imágenes",
        "Local terminal shell, server clipboard, command marks and images",
    ),
    (
        "Direcciones web y palabras resaltadas en los terminales",
        "Web addresses and highlighted words in the terminals",
    ),
    (
        "Atajos de teclado, pegar con el botón derecho y seleccionar en el terminal",
        "Keyboard shortcuts, right-click paste and selecting in the terminal",
    ),
    (
        "Reconexión, keepalive, agente SSH y proxy de salida",
        "Reconnection, keepalive, SSH agent and outgoing proxy",
    ),
    (
        "Cliente RDP y servidor X para las aplicaciones gráficas que llegan por SSH",
        "RDP client and X server for the graphical apps that come over SSH",
    ),
    (
        "Editor de los ficheros remotos y registro de las sesiones",
        "Editor for remote files and session logging",
    ),
    (
        "Bloqueo del baúl, desbloqueo con el sistema y Bitwarden",
        "Vault locking, unlocking with the system and Bitwarden",
    ),
    (
        "La barra de información bajo los terminales SSH",
        "The info bar below SSH terminals",
    ),
    (
        "Organizar los botones de la barra de arriba",
        "Arrange the buttons of the top bar",
    ),
    (
        "Importar equipos, copias de seguridad, sincronización entre tus equipos y \
         carpetas compartidas",
        "Importing hosts, backups, sync between your computers and shared folders",
    ),
    // Buscador.
    (
        "🔍 Buscar en los ajustes (Ctrl+F)",
        "🔍 Search settings (Ctrl+F)",
    ),
    ("Borrar la búsqueda", "Clear the search"),
    ("Ir a esta categoría", "Go to this category"),
    ("Nada coincide", "Nothing matches"),
    (
        "Ningún ajuste habla de «{busqueda}». Prueba con otra palabra.",
        "No setting mentions “{busqueda}”. Try another word.",
    ),
    // Apartados nuevos.
    ("Temas y letra", "Themes and font"),
    (
        "El tema (o el automático, que sigue al modo claro u oscuro del sistema), sus \
         colores y la letra y su tamaño se eligen en la ventana de temas.",
        "The theme (or the automatic one, which follows the system's light or dark mode), \
         its colors and the font and its size are chosen in the themes window.",
    ),
    ("🎨 Temas…", "🎨 Themes…"),
    ("Ventana", "Window"),
    ("Pestañas", "Tabs"),
    ("Bloqueo del baúl", "Vault locking"),
];
