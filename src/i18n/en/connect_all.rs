//! (Véase `mod.rs`.) «Conectar con todos»: la entrada de los menús del
//! árbol, la lista con casillas y lo que se cuenta de la tanda.

pub(super) const T: super::Table = &[
    // --- En los menús de carpetas y vistas ---------------------------------
    ("🔌 Conectar con todos ({n})…", "🔌 Connect to all ({n})…"),
    (
        "Elige con cuáles en una lista y se abren de una vez, si quieres en mosaico y \
         escribiendo en todos a la vez",
        "Choose which ones from a list and they all open at once, as tiles and typing in all of \
         them if you like",
    ),
    // --- La lista ----------------------------------------------------------
    ("Conectar con todos", "Connect to all"),
    ("Equipos de «{nombre}»", "Hosts in “{nombre}”"),
    ("{n} de {total}", "{n} of {total}"),
    ("ya conectado", "already connected"),
    ("se abre en otro programa", "opens in another program"),
    ("esta edición no lo tiene", "not in this edition"),
    // --- Qué hacer con los terminales --------------------------------------
    ("Ponerlos en mosaico", "Lay them out as tiles"),
    (
        "Los terminales se ven a la vez en la vista dividida. Los escritorios y los exploradores \
         de ficheros se quedan en su pestaña",
        "The terminals are shown at the same time in the split view. Desktops and file browsers \
         stay in their own tab",
    ),
    (
        "Caben {max} a la vez: el otro se queda en su pestaña.",
        "{max} fit at once: the other one stays in its tab.",
    ),
    (
        "Caben {max} a la vez: los otros {n} se quedan en su pestaña.",
        "{max} fit at once: the other {n} stay in their tabs.",
    ),
    ("Escribir en todos a la vez", "Type in all of them at once"),
    (
        "Lo que teclees en uno de estos terminales va a todos ellos. Se apaga en «📡 Difusión»",
        "What you type in one of these terminals goes to all of them. Turn it off in \
         “📡 Broadcast”",
    ),
    (
        "Se activa cuando acaben de conectar, y solo en los que hayan entrado.",
        "It turns on once they have finished connecting, and only in the ones that got in.",
    ),
    (
        "Hacen falta dos terminales o más",
        "Two or more terminals are needed",
    ),
    // --- Empezar -----------------------------------------------------------
    ("Conectar con {n}", "Connect to {n}"),
    (
        "Vas a conectar con {n} equipos de una vez. ¿Seguro?",
        "You are about to connect to {n} hosts at once. Are you sure?",
    ),
    ("Sí, conectar", "Yes, connect"),
    (
        "Aún se está conectando con otros equipos ({hechos} de {total}): espera a que acabe o \
         páralo en «⏱ Actividad».",
        "Still connecting to other hosts ({hechos} of {total}): wait until it finishes or stop \
         it in “⏱ Activity”.",
    ),
    (
        "Con el baúl abierto, todos entran con lo que tienes guardado. Sin él, cada equipo \
         preguntará lo suyo.",
        "With the vault open, they all log in with what you have saved. Without it, each host \
         will ask for its own.",
    ),
    // --- Mientras dura -----------------------------------------------------
    (
        "Conectando con todos: {hechos} de {total}",
        "Connecting to all: {hechos} of {total}",
    ),
    (
        "No conectar con los que faltan. Los que ya han entrado se quedan abiertos",
        "Do not connect to the rest. The ones that already got in stay open",
    ),
    ("{n} equipos de «{nombre}»", "{n} hosts in “{nombre}”"),
    ("Conectando: {lista}", "Connecting: {lista}"),
    (
        "Falta contestar en su pestaña: {lista}",
        "Waiting for your answer in its tab: {lista}",
    ),
    ("Esperando al baúl…", "Waiting for the vault…"),
    // --- Al acabar ---------------------------------------------------------
    ("Conectado con {equipo}.", "Connected to {equipo}."),
    (
        "Conectado con los {n} equipos.",
        "Connected to all {n} hosts.",
    ),
    (
        "Conectado con {n} de {total} equipos.",
        "Connected to {n} of {total} hosts.",
    ),
    (
        "Parado: conectado con {n} de {total} equipos.",
        "Stopped: connected to {n} of {total} hosts.",
    ),
    ("No ha entrado {equipo}.", "Could not connect to {equipo}."),
    ("No han entrado: {lista}.", "Could not connect to: {lista}."),
    (
        "No ha entrado ninguno de los {n} equipos: {lista}.",
        "Could not connect to any of the {n} hosts: {lista}.",
    ),
    ("{lista} y {n} más", "{lista} and {n} more"),
    (
        "Lo que escribas en uno va a los {n}.",
        "What you type in one goes to all {n}.",
    ),
    ("la conexión se ha cerrado", "the connection was closed"),
    ("no contesta", "it does not answer"),
    ("ya no está en el árbol", "it is no longer in the tree"),
    ("Parado", "Stopped"),
    (
        "Ya no queda abierta ninguna de sus pestañas",
        "None of its tabs is open any more",
    ),
];
