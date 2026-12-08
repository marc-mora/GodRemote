//! (Véase `mod.rs`.) Avisar si cambia un fichero del servidor.

pub(super) const T: super::Table = &[
    // --- Cómo se llega -----------------------------------------------------
    ("👁 Vigilar los cambios…", "👁 Watch for changes…"),
    (
        "Ficheros del servidor que se vigilan",
        "Server files being watched",
    ),
    ("👁 Ficheros vigilados", "👁 Watched files"),
    ("Ficheros vigilados", "Watched files"),
    ("👁 Ficheros vigilados…", "👁 Watched files…"),
    ("👁 Ficheros vigilados… (1)", "👁 Watched files… (1)"),
    ("👁 Ficheros vigilados… ({n})", "👁 Watched files… ({n})"),
    (
        "Mirar cada cierto tiempo un fichero del servidor y avisar si cambia",
        "Look at a file on the server every so often and warn you if it changes",
    ),
    (
        "avisar si cambia un fichero del servidor",
        "warn me if a file on the server changes",
    ),
    (
        "Solo se pueden vigilar ficheros de un equipo guardado",
        "Only files on a saved host can be watched",
    ),
    (
        "«{fichero}» ya estaba vigilado",
        "\"{fichero}\" was already being watched",
    ),
    (
        "No se pueden vigilar más de {max} ficheros",
        "No more than {max} files can be watched",
    ),
    // --- La ventana y la lista ---------------------------------------------
    (
        "Miran cada cierto tiempo un fichero del servidor y avisan si cambia su fecha, su tamaño \
         o su contenido, con GodRemote abierto.",
        "They look at a file on the server every so often and warn you if its date, size or \
         contents change, with GodRemote open.",
    ),
    ("➕ Vigilar otro fichero…", "➕ Watch another file…"),
    ("Todavía no hay ninguno.", "There are none yet."),
    ("Mirarlo cuando le toque", "Look at it when it is due"),
    ("▶ Mirar ahora", "▶ Look now"),
    ("🔍 Ver qué cambió", "🔍 See what changed"),
    (
        "Compara la última copia guardada con el fichero tal como está ahora",
        "Compares the last saved copy with the file as it is now",
    ),
    ("{equipo}:{ruta} · {aviso}", "{equipo}:{ruta} · {aviso}"),
    ("Todavía no se ha mirado.", "It has not been looked at yet."),
    (
        "Visto {cuando}: {tamano}, del {fecha}",
        "Seen {cuando}: {tamano}, dated {fecha}",
    ),
    ("Último cambio: {cuando}", "Last change: {cuando}"),
    (
        "Ya no está o no se puede leer.",
        "It is gone, or cannot be read.",
    ),
    (
        "No se pudo mirar: {motivo}",
        "Could not look at it: {motivo}",
    ),
    (
        "Demasiado grande para comprobar el contenido: solo se miran la fecha y el tamaño.",
        "Too big to check the contents: only the date and size are watched.",
    ),
    // --- El formulario -----------------------------------------------------
    ("Nuevo fichero vigilado", "New watched file"),
    ("Fichero vigilado", "Watched file"),
    ("Fichero del servidor", "File on the server"),
    ("Falta la ruta del fichero", "The file path is missing"),
    ("La ruta es demasiado larga", "The path is too long"),
    (
        "Eso es una carpeta: se vigila un fichero",
        "That is a folder: what is watched is a file",
    ),
    ("Mirarlo cada", "Look at it every"),
    (" s", " s"),
    ("cada {tiempo}", "every {tiempo}"),
    ("en la barra de estado", "in the status bar"),
    ("con un aviso del sistema", "with a system notice"),
    (
        "en la barra y con un aviso del sistema",
        "in the status bar and with a system notice",
    ),
    (
        "Se compara la fecha, el tamaño y la suma SHA-256 del contenido. Los ficheros de más de \
         {tamano} no se leen: de ellos solo se miran la fecha y el tamaño.",
        "The date, the size and the SHA-256 sum of the contents are compared. Files bigger than \
         {tamano} are not read: of those, only the date and size are watched.",
    ),
    // --- Los avisos --------------------------------------------------------
    (
        "«{fichero}» de {equipo} ha cambiado: {cambios}",
        "\"{fichero}\" on {equipo} has changed: {cambios}",
    ),
    (
        "«{fichero}» de {equipo} ya no está o no se puede leer",
        "\"{fichero}\" on {equipo} is gone, or cannot be read",
    ),
    (
        "«{fichero}» de {equipo} ha vuelto, igual que estaba",
        "\"{fichero}\" on {equipo} is back, just as it was",
    ),
    (
        "«{fichero}» de {equipo} ha vuelto, y ha cambiado: {cambios}",
        "\"{fichero}\" on {equipo} is back, and has changed: {cambios}",
    ),
    (
        "«{fichero}» de {equipo} no se pudo mirar: {motivo}",
        "\"{fichero}\" on {equipo} could not be looked at: {motivo}",
    ),
    (
        "fecha, de {antes} a {ahora}",
        "date, from {antes} to {ahora}",
    ),
    (
        "tamaño, de {antes} a {ahora}",
        "size, from {antes} to {ahora}",
    ),
    (
        "el contenido (la suma SHA-256 es otra)",
        "the contents (the SHA-256 sum is different)",
    ),
    ("fecha desconocida", "unknown date"),
    (
        "(demasiado grande para comprobar el contenido: solo se miran la fecha y el tamaño)",
        "(too big to check the contents: only the date and size are watched)",
    ),
    // --- Lo que puede salir mal --------------------------------------------
    (
        "es una carpeta, no un fichero",
        "it is a folder, not a file",
    ),
    ("no es un fichero normal", "it is not a regular file"),
    (
        "vigilar un fichero necesita SFTP",
        "watching a file needs SFTP",
    ),
    ("un equipo desconocido", "an unknown host"),
    (
        "su equipo ya no está en el árbol",
        "its host is no longer in the tree",
    ),
    (
        "falta una contraseña (¿está bloqueado el baúl?): no se ha podido mirar",
        "a password is missing (is the vault locked?): it could not be looked at",
    ),
    (
        "No hay ninguna copia anterior de este fichero: o no se ha visto ningún cambio todavía, o \
         era demasiado grande para guardarla",
        "There is no earlier copy of this file: either no change has been seen yet, or it was too \
         big to save one",
    ),
    (
        "No se pudo guardar la copia de «{fichero}»: {error}",
        "Could not save the copy of \"{fichero}\": {error}",
    ),
    (
        "No se pudieron guardar los ficheros vigilados: {error}",
        "Could not save the watched files: {error}",
    ),
];
