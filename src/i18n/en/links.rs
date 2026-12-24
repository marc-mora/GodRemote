//! (Véase `mod.rs`.) Abrir los enlaces de los terminales: con un clic, por
//! el navegador del servidor o por un túnel.

pub(super) const T: super::Table = &[
    // --- src/terminal/links.rs ---
    (
        "Mayús + clic para abrir el enlace",
        "Shift + click to open the link",
    ),
    ("Ctrl+clic para abrirlo", "Ctrl+click to open it"),
    ("Cmd+clic para abrirlo", "Cmd+click to open it"),
    (
        "⚠ Este enlace no lleva a donde parece",
        "⚠ This link does not go where it seems",
    ),
    (
        "Su texto dice «{shown}», pero lleva a:",
        "Its text says “{shown}”, but it goes to:",
    ),
    (
        "Lo que hay delante de la arroba es un nombre de usuario, no el sitio. Lleva a:",
        "What comes before the at sign is a user name, not the site. It goes to:",
    ),
    ("Abrir de todos modos", "Open anyway"),
    ("Esc cancela", "Esc cancels"),
    // --- El menú del terminal ---
    ("🌐 Abrir por este servidor", "🌐 Open through this server"),
    (
        "En el navegador que sale por este servidor: la página verá llegar la visita desde él, \
         no desde esta máquina",
        "In the browser that goes out through this server: the page will see the visit coming \
         from it, not from this machine",
    ),
    // --- src/ui/links_view.rs y src/ui/browser_view.rs ---
    (
        "Se abre en el navegador que sale por «{nombre}»: es el localhost de ese equipo",
        "Opens in the browser that goes out through “{nombre}”: it is that host's localhost",
    ),
    (
        "Se abre por el túnel que ya tienes hacia ese puerto de «{nombre}»",
        "Opens through the tunnel you already have to that port of “{nombre}”",
    ),
    (
        "Se abre como {url}, por el túnel que ya tienes hacia ese puerto de «{nombre}»",
        "Opens as {url}, through the tunnel you already have to that port of “{nombre}”",
    ),
    (
        "Abriendo el enlace en el navegador de «{nombre}»…",
        "Opening the link in the browser of “{nombre}”…",
    ),
    (
        "Abierto con el navegador de tu sistema, sin pasar por «{nombre}»: {error}",
        "Opened with your system's browser, without going through “{nombre}”: {error}",
    ),
    // --- Ajustes ➡ Resaltado y enlaces (y su nombre al sincronizar) ---
    ("Reconocer las direcciones web", "Recognize web addresses"),
    (
        "También se abren y se copian con el botón derecho",
        "They can also be opened and copied with the right button",
    ),
    (
        "Abrir los enlaces con un clic (si no, con Ctrl+clic)",
        "Open links with one click (otherwise, with Ctrl+click)",
    ),
    (
        "Abrir los enlaces con un clic (si no, con Cmd+clic)",
        "Open links with one click (otherwise, with Cmd+click)",
    ),
    (
        "El doble clic elige la palabra y arrastrar selecciona, también desde un enlace. Si la \
         aplicación del servidor usa el ratón, los enlaces se abren con Mayús + clic",
        "Double click picks the word and dragging selects, also from a link. If the application \
         on the server uses the mouse, links open with Shift + click",
    ),
    ("enlaces con un clic", "links with one click"),
];
