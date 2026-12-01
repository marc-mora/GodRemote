//! (Véase `mod.rs`.) Navegador tunelizado por el servidor elegido.

pub(super) const T: super::Table = &[
    // --- La acción y lo que se ve mientras está abierto ------------------
    ("🌐 Navegador", "🌐 Browser"),
    ("🌐 Navegador ⏹", "🌐 Browser ⏹"),
    ("🌐 Navegador del equipo", "🌐 Host browser"),
    ("🌐 Navegadores abiertos", "🌐 Open browsers"),
    ("abrir el navegador del equipo", "open the host browser"),
    (
        "Navegador del equipo de este terminal",
        "Browser for this terminal's host",
    ),
    (
        "Abre el navegador de esta máquina con todo su tráfico por este servidor: en él, \
         localhost es el del servidor",
        "Opens this computer's browser with all of its traffic going through this server: in it, \
         localhost is the server's",
    ),
    (
        "El navegador de este equipo está abierto: su tráfico sale por esta conexión (SOCKS5 en \
         127.0.0.1:{puerto}). Pulsa para cerrarlo.",
        "This host's browser is open: its traffic goes through this connection (SOCKS5 on \
         127.0.0.1:{puerto}). Click to close it.",
    ),
    ("Abriendo el navegador…", "Opening the browser…"),
    (
        "Abriendo el túnel del navegador…",
        "Opening the browser tunnel…",
    ),
    ("Conectando…", "Connecting…"),
    ("Abre un terminal SSH", "Open an SSH terminal"),
    (
        "todo su tráfico por el servidor",
        "all its traffic via the server",
    ),
    (
        "El navegador de «{nombre}» ya está abierto",
        "The browser for \u{201c}{nombre}\u{201d} is already open",
    ),
    (
        "El navegador tunelizado solo vale en equipos SSH",
        "The tunnelled browser only works with SSH hosts",
    ),
    (
        "Navegador de «{nombre}»: {error}",
        "{nombre} browser: {error}",
    ),
    (
        "Cerrar el navegador y su túnel",
        "Close the browser and its tunnel",
    ),
    (
        "SOCKS5 en 127.0.0.1:{puerto}",
        "SOCKS5 on 127.0.0.1:{puerto}",
    ),
    ("abriéndose…", "opening…"),
    (
        "Ninguno. «🌐 Navegador» en el menú de un equipo SSH abre el navegador de esta máquina \
         con todo su tráfico por ese servidor.",
        "None. \u{201c}🌐 Browser\u{201d} in an SSH host's menu opens this computer's browser \
         with all of its traffic going through that server.",
    ),
    (
        "Se perdió la conexión con el servidor",
        "The connection to the server was lost",
    ),
    (
        "No se pudo abrir el proxy SOCKS5 del navegador",
        "The browser's SOCKS5 proxy could not be opened",
    ),
    (
        "No se pudo ejecutar {program}: {error}",
        "Could not run {program}: {error}",
    ),
    // --- Ajustes ----------------------------------------------------------
    ("Navegador tunelizado", "Tunnelled browser"),
    ("Navegador", "Browser"),
    ("Comprobar", "Check"),
    ("Elegir el navegador", "Choose the browser"),
    ("el que se encuentre", "whichever is found"),
    (
        "«🌐 Navegador» en un equipo SSH abre el navegador que ya tengas instalado (Chromium, \
         Chrome, Edge, Brave) con todo su tráfico por ese servidor: en esa ventana, localhost es \
         el del servidor. GodRemote no instala ningún navegador.",
        "\u{201c}🌐 Browser\u{201d} on an SSH host opens the browser you already have installed \
         (Chromium, Chrome, Edge, Brave) with all of its traffic going through that server: in \
         that window, localhost is the server's. GodRemote installs no browser.",
    ),
    (
        "Ruta del navegador (o su nombre, si está en el PATH). Vacío, se usa el primero que se \
         encuentre en este equipo. Es de este equipo: no se sincroniza",
        "Path of the browser (or its name, if it is on the PATH). Empty, the first one found on \
         this computer is used. It belongs to this computer: it is not synchronized",
    ),
    ("Buscando el navegador…", "Looking for the browser…"),
    (
        "Ver qué navegador se usará y su versión",
        "See which browser will be used and its version",
    ),
    (
        "Se usará {ruta} ({version})",
        "{ruta} will be used ({version})",
    ),
    ("no dice su versión", "it does not report its version"),
    ("Descargar Chromium", "Download Chromium"),
    (
        "No se encontró ningún navegador basado en Chromium. Instala Chromium, Google Chrome, \
         Microsoft Edge o Brave, o indica su ruta en ⚙ Ajustes → Conexiones → Navegador \
         tunelizado.",
        "No Chromium-based browser was found. Install Chromium, Google Chrome, Microsoft Edge or \
         Brave, or give its path in ⚙ Settings → Connections → Tunnelled browser.",
    ),
    (
        "No existe el navegador {ruta}",
        "There is no browser at {ruta}",
    ),
    (
        "Ventana limpia, sin barra de direcciones",
        "Clean window, without an address bar",
    ),
    (
        "Solo tiene efecto en los equipos con «Navegador: página de inicio» puesta en su ficha: \
         sin barra y sin página de inicio no habría a dónde ir",
        "It only takes effect on hosts with \u{201c}Browser: start page\u{201d} set in their \
         form: with neither a bar nor a start page there would be nowhere to go",
    ),
    // --- El perfil de cada equipo ----------------------------------------
    (
        "Cada equipo tiene su propio perfil del navegador en la carpeta de datos de GodRemote, \
         solo para tu usuario: sus cookies y sus sesiones no se mezclan con las de tu navegador \
         ni con las de otros servidores.",
        "Each host has its own browser profile in GodRemote's data folder, readable only by your \
         user: its cookies and sessions are not mixed with those of your own browser or with \
         those of other servers.",
    ),
    (
        "🗑 Borrar los perfiles guardados",
        "🗑 Delete the saved profiles",
    ),
    ("No hay ningún perfil guardado", "There is no saved profile"),
    ("Perfiles borrados: {n}", "Profiles deleted: {n}"),
    (
        "No se pudieron borrar: {error}",
        "They could not be deleted: {error}",
    ),
    ("{n} equipo(s) con perfil", "{n} host(s) with a profile"),
    (
        "🗑 Borrar el perfil del navegador",
        "🗑 Delete the browser profile",
    ),
    (
        "Olvida las cookies y las sesiones que el navegador tunelizado haya guardado de este \
         equipo",
        "Forgets the cookies and sessions that the tunnelled browser has saved for this host",
    ),
    ("Perfil del navegador borrado", "Browser profile deleted"),
    (
        "No se pudo borrar el perfil: {error}",
        "The profile could not be deleted: {error}",
    ),
    (
        "No se pudo crear el perfil del navegador: {error}",
        "The browser profile could not be created: {error}",
    ),
    // --- La página de inicio de cada equipo -------------------------------
    ("Navegador: página de inicio", "Browser: start page"),
    (
        "vacío: la página en blanco del navegador",
        "empty: the browser's blank page",
    ),
    (
        "Dirección que abre «🌐 Navegador» en este equipo, por ejemplo https://localhost:8006. \
         Solo http:// y https://. Vacía, se abre la ventana en blanco y escribes la dirección \
         que quieras en su barra",
        "Address that \u{201c}🌐 Browser\u{201d} opens on this host, for example \
         https://localhost:8006. Only http:// and https://. Empty, the window opens blank and \
         you type whichever address you want in its bar",
    ),
    (
        "La página de inicio del navegador tiene que empezar por http:// o https://",
        "The browser start page has to begin with http:// or https://",
    ),
    (
        "La página de inicio del navegador no puede llevar espacios",
        "The browser start page cannot contain spaces",
    ),
    (
        "La página de inicio del navegador no puede pasar de {max} caracteres",
        "The browser start page cannot be longer than {max} characters",
    ),
    ("página de inicio del navegador", "browser start page"),
];
