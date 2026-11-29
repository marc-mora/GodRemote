//! tmux integrado: el selector de sesiones, la cabecera del terminal y la
//! opción de la ficha del equipo y de la carpeta. (Véase `mod.rs`.)

pub(super) const T: super::Table = &[
    // --- La opción, en la ficha del equipo y de la carpeta ---------------
    ("No", "No"),
    ("Preguntar al conectar", "Ask when connecting"),
    ("Siempre esta sesión:", "Always this session:"),
    (
        "Siempre la sesión «{name}»",
        "Always the session \"{name}\"",
    ),
    ("nombre", "name"),
    (
        "Como su carpeta «{folder}»: {mode}",
        "As its folder \"{folder}\": {mode}",
    ),
    ("tmux en sus equipos SSH", "tmux on its SSH hosts"),
    ("Sin definir", "Not defined"),
    (
        "Con tmux en el servidor, la pestaña entra en una sesión de tmux en lugar de en una shell \
         suelta: si se corta la red, al reconectar vuelve a la misma sesión, con lo que tuviera en \
         marcha. «Preguntar» enseña al conectar las sesiones que hay; «Siempre» entra directamente \
         en la indicada (y la crea si no existe). Las órdenes al conectar solo se envían cuando la \
         sesión se acaba de crear.",
        "With tmux on the server, the tab goes into a tmux session instead of a plain shell: if \
         the network drops, reconnecting goes back to the same session, with whatever it had \
         running. \"Ask\" shows the existing sessions when connecting; \"Always\" goes straight \
         into the given one (and creates it if it does not exist). The commands on connect are \
         only sent when the session has just been created.",
    ),
    (
        "El nombre de la sesión de tmux solo puede llevar letras sin acentos, cifras, «_» y «-» \
         (hasta {max})",
        "The tmux session name can only contain unaccented letters, digits, \"_\" and \"-\" (up \
         to {max})",
    ),
    // --- Al conectar -----------------------------------------------------
    (
        "El servidor no permite ejecutar órdenes",
        "The server does not allow running commands",
    ),
    (
        "el servidor no ha contestado a tiempo",
        "the server did not answer in time",
    ),
    (
        "El servidor no tiene tmux: se abre la shell normal.",
        "The server does not have tmux: opening the normal shell.",
    ),
    (
        "No se pudo consultar tmux en el servidor ({error}): se abre la shell normal.",
        "Could not ask tmux on the server ({error}): opening the normal shell.",
    ),
    (
        "No se pudo consultar tmux en el servidor ({error}): se intenta entrar igualmente.",
        "Could not ask tmux on the server ({error}): trying to go in anyway.",
    ),
    // --- El selector -----------------------------------------------------
    (
        "Sesiones de tmux del servidor",
        "tmux sessions on the server",
    ),
    (
        "Cambiar a otra sesión de tmux",
        "Switch to another tmux session",
    ),
    (
        "El servidor no tiene ninguna sesión de tmux abierta.",
        "The server has no tmux session open.",
    ),
    ("1 ventana", "1 window"),
    ("{n} ventanas", "{n} windows"),
    ("libre", "free"),
    ("en uso", "in use"),
    ("en uso por {n}", "in use by {n}"),
    ("creada {when}", "created {when}"),
    ("(esta pestaña)", "(this tab)"),
    (
        "Su nombre lleva caracteres que GodRemote no pone en una orden (solo letras sin acentos, \
         cifras, «_», «-» y «.»): no se puede elegir desde aquí",
        "Its name has characters that GodRemote does not put in a command (only unaccented \
         letters, digits, \"_\", \"-\" and \".\"): it cannot be chosen from here",
    ),
    ("➕ Nueva sesión:", "➕ New session:"),
    ("Crear y entrar", "Create and enter"),
    ("Sin tmux: la shell normal", "No tmux: the normal shell"),
    ("Cancelar", "Cancel"),
    (
        "⬆⬇ elegir · Intro entrar · Esc sin tmux",
        "⬆⬇ choose · Enter goes in · Esc no tmux",
    ),
    (
        "⬆⬇ elegir · Intro entrar · Esc cancela",
        "⬆⬇ choose · Enter goes in · Esc cancels",
    ),
    // --- La cabecera del terminal ----------------------------------------
    (
        "Esta pestaña está en esa sesión de tmux del servidor: al reconectar vuelve a ella, con \
         lo que tuviera en marcha",
        "This tab is in that tmux session on the server: reconnecting goes back to it, with \
         whatever it had running",
    ),
    ("Soltar la sesión", "Detach the session"),
    (
        "Cierra la pestaña y deja la sesión de tmux viva en el servidor, con lo que tenga en \
         marcha",
        "Closes the tab and leaves the tmux session alive on the server, with whatever it has \
         running",
    ),
    ("Cambiar de sesión…", "Switch session…"),
    (
        "Pasar esta pestaña a otra sesión de tmux del servidor, o a una nueva",
        "Move this tab to another tmux session on the server, or to a new one",
    ),
    (
        "El servidor no ha dicho en qué terminal está el cliente de tmux",
        "The server did not say which terminal the tmux client is on",
    ),
    (
        "Sesión de tmux soltada: sigue en el servidor",
        "tmux session detached: it is still on the server",
    ),
    // --- Cambiar de sesión -----------------------------------------------
    (
        "No se puede cambiar de sesión: la conexión ya no está",
        "Cannot switch session: the connection is gone",
    ),
    ("el servidor no tiene tmux", "the server does not have tmux"),
    (
        "No se pudieron consultar las sesiones de tmux: {error}",
        "Could not list the tmux sessions: {error}",
    ),
    (
        "No se pudo cambiar de sesión de tmux: {error}",
        "Could not switch tmux session: {error}",
    ),
    (
        "el nombre de la sesión no es válido",
        "the session name is not valid",
    ),
    (
        "tmux no pudo hacerlo (código {code})",
        "tmux could not do it (code {code})",
    ),
];
