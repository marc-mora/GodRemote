//! (Véase `mod.rs`.) Otra consola en el mismo equipo por la conexión que ya
//! está abierta, y «Abrir terminal aquí» y «Copiar la ruta» del explorador.

pub(super) const T: super::Table = &[
    // --- src/console.rs, src/ssh.rs ---
    (
        "La conexión que ya había no responde: se abre una nueva.",
        "The existing connection is not responding: opening a new one.",
    ),
    (
        "El servidor no admite otra consola en la misma conexión: se abre una nueva.",
        "The server does not allow another console on the same connection: opening a new one.",
    ),
    (
        "No se ha podido entrar en esa carpeta: la consola empieza en la de inicio.",
        "That folder could not be entered: the console starts in the home folder.",
    ),
    // --- src/terminal/another.rs ---
    ("🗗 Otra consola aquí", "🗗 Another console here"),
    (
        "Abre otra pestaña por esta misma conexión y en la misma carpeta, sin volver a entrar",
        "Opens another tab over this same connection and in the same folder, without logging in \
         again",
    ),
    (
        "Para abrir otra consola hace falta un terminal SSH conectado",
        "Opening another console needs a connected SSH terminal",
    ),
    // --- src/ui/sftp_view/here.rs ---
    ("💻 Abrir terminal aquí", "💻 Open terminal here"),
    (
        "En otra pestaña, por esta misma conexión: sin volver a entrar",
        "In another tab, over this same connection: no need to log in again",
    ),
    ("📋 Copiar la ruta", "📋 Copy the path"),
    ("📋 Copiar las rutas", "📋 Copy the paths"),
    // --- src/keymap.rs, src/ui/menu_bar.rs ---
    ("Otra consola aquí", "Another console here"),
    (
        "abrir otra consola en el mismo equipo",
        "opening another console on the same host",
    ),
];
