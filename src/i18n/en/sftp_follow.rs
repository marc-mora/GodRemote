//! (Véase `mod.rs`.) SFTP: seguir un log, comparar ficheros y copia programada.

pub(super) const T: super::Table = &[
    // --- Seguir un fichero: el menú y la ventana ---------------------------
    ("📜 Seguir", "📜 Follow"),
    ("📜 Seguir ficheros", "📜 Follow files"),
    ("Seguir ficheros", "Follow files"),
    ("Dejar de seguir", "Stop following"),
    ("✖ Dejar de seguir", "✖ Stop following"),
    (
        "Cierra la conexión de este fichero",
        "Closes this file's connection",
    ),
    (
        "Solo se pueden seguir ficheros de un equipo guardado",
        "Only files on a saved host can be followed",
    ),
    (
        "Seguir un fichero necesita SFTP: esta conexión no lo es",
        "Following a file needs SFTP, and this connection is not SFTP",
    ),
    (
        "Ese equipo ya no está en el árbol",
        "That host is no longer in the tree",
    ),
    // --- Pausa, filtro y recuento ------------------------------------------
    ("⏸ Pausa", "⏸ Pause"),
    ("▶ Seguir", "▶ Resume"),
    (
        "En pausa se deja de mover, pero lo que llega se sigue guardando",
        "While paused it stops moving, but whatever arrives is still kept",
    ),
    ("Filtrar por texto…", "Filter by text…"),
    (
        "Solo se ven las líneas que lo contienen; al quitarlo vuelven todas (nada se pierde)",
        "Only the lines containing it are shown; clearing it brings them all back (nothing is \
         lost)",
    ),
    ("Ir al final", "Stay at the end"),
    ("🗑 Vaciar", "🗑 Clear"),
    (
        "Olvida lo recibido hasta ahora; se sigue leyendo",
        "Forgets what has arrived so far; it keeps reading",
    ),
    ("📋 Copiar", "📋 Copy"),
    (
        "Copia al portapapeles las líneas que se ven",
        "Copies the lines on screen to the clipboard",
    ),
    ("Copiado al portapapeles", "Copied to the clipboard"),
    ("💾 Guardar…", "💾 Save…"),
    (
        "Guarda en un fichero de este equipo las líneas que se ven",
        "Saves the lines on screen to a file on this computer",
    ),
    ("Guardar lo que se ve", "Save what is on screen"),
    ("Guardado en {path}", "Saved to {path}"),
    (
        "No se pudo guardar en {path}: {error}",
        "Could not save to {path}: {error}",
    ),
    (
        "{n} líneas ({total} desde el principio); tope: {max}",
        "{n} lines ({total} since the start); limit: {max}",
    ),
    (
        "· se han olvidado las {n} más viejas",
        "· the {n} oldest were forgotten",
    ),
    ("· {n} líneas nuevas esperando", "· {n} new lines waiting"),
    ("Esperando líneas nuevas…", "Waiting for new lines…"),
    (
        "Ninguna línea contiene el filtro.",
        "No line contains the filter.",
    ),
    // --- Cortes y rotación --------------------------------------------------
    (
        "Se empieza por el final del fichero; lo anterior no se ve.",
        "Starting at the end of the file; what came before is not shown.",
    ),
    (
        "Se ha perdido la conexión: {error}",
        "The connection was lost: {error}",
    ),
    (
        "Conexión recuperada: se sigue desde el byte {at}.",
        "Connection recovered: carrying on from byte {at}.",
    ),
    ("No se pudo leer: {error}", "Could not read: {error}"),
    (
        "El fichero ya no está: se espera a que vuelva.",
        "The file is gone: waiting for it to come back.",
    ),
    (
        "El fichero ha vuelto: se empieza de nuevo por el principio.",
        "The file is back: starting again from the beginning.",
    ),
    (
        "El fichero se ha truncado o sustituido: se empieza de nuevo.",
        "The file was truncated or replaced: starting again.",
    ),
    (
        "Se ha dejado de seguir el fichero.",
        "The file is no longer being followed.",
    ),
    (
        "Se ha dejado de seguir: {error}",
        "Stopped following: {error}",
    ),
    // --- Ajustes -------------------------------------------------------------
    (
        "Líneas que se guardan de cada fichero seguido",
        "Lines kept for each followed file",
    ),
    (
        "Con «📜 Seguir» en el menú del botón derecho de un fichero del explorador se va viendo \
         lo que se le añade. Solo se guardan las últimas líneas: al pasar de este tope se olvidan \
         las más viejas (y se dice cuántas)",
        "With \"📜 Follow\" in the right-click menu of a file in the explorer you see what gets \
         appended to it. Only the last lines are kept: past this limit the oldest ones are \
         forgotten (and it says how many)",
    ),
    ("lineas seguidas", "followed lines"),
    // --- Comparar dos ficheros ----------------------------------------------
    (
        "🔍 Comparar con el otro panel…",
        "🔍 Compare with the other pane…",
    ),
    (
        "No hay con qué comparar «{name}»: marca un fichero en el otro panel, o abre la carpeta \
         donde esté el del mismo nombre.",
        "Nothing to compare \"{name}\" with: select a file in the other pane, or open the folder \
         that holds the one with the same name.",
    ),
    (
        "Es el mismo fichero en los dos paneles.",
        "It is the same file in both panes.",
    ),
    ("🔍 Comparar ficheros", "🔍 Compare files"),
    ("🔍 Ver las diferencias…", "🔍 See the differences…"),
    (
        "Abre los dos ficheros lado a lado, con las líneas que cambian marcadas",
        "Opens both files side by side, with the lines that change marked",
    ),
    (
        "Solo se pueden comparar ficheros de un equipo guardado",
        "Only files on a saved host can be compared",
    ),
    (
        "Comparar ficheros necesita SFTP: esta conexión no lo es",
        "Comparing files needs SFTP, and this connection is not SFTP",
    ),
    ("Izquierda:", "Left:"),
    ("Derecha:", "Right:"),
    ("{path}: {error}", "{path}: {error}"),
    ("Leyendo los dos ficheros…", "Reading both files…"),
    (
        "Los dos ficheros tienen el mismo texto.",
        "Both files have the same text.",
    ),
    (
        "Líneas distintas: {changed} · solo a la izquierda: {only_left} · solo a la derecha: \
         {only_right}",
        "Differing lines: {changed} · only on the left: {only_left} · only on the right: \
         {only_right}",
    ),
    (
        "Los dos ficheros son demasiado grandes y distintos para emparejar sus líneas: se \
         enseñan enteros, uno frente a otro.",
        "Both files are too big and too different to pair up their lines: they are shown whole, \
         one against the other.",
    ),
    (
        "Los finales de línea son distintos ({izquierda} y {derecha}); no cuentan como \
         diferencia.",
        "The line endings differ ({izquierda} and {derecha}); they do not count as a difference.",
    ),
    ("mezclados", "mixed"),
    // --- Copiar de un lado al otro ------------------------------------------
    (
        "➡ Copiar el fichero entero a la derecha",
        "➡ Copy the whole file to the right",
    ),
    (
        "⬅ Copiar el fichero entero a la izquierda",
        "⬅ Copy the whole file to the left",
    ),
    (
        "Deja el fichero de destino igual que el de origen, con sus mismos bytes",
        "Leaves the destination file just like the source one, with the same bytes",
    ),
    (
        "➡ Copiar este bloque a la derecha",
        "➡ Copy this block to the right",
    ),
    (
        "⬅ Copiar este bloque a la izquierda",
        "⬅ Copy this block to the left",
    ),
    (
        "Elige una línea distinta de la lista para copiar su bloque",
        "Pick a differing line in the list to copy its block",
    ),
    ("Copiado.", "Copied."),
    (
        "No se ha copiado: el fichero de destino ha cambiado en el servidor desde que se leyó. \
         Vuelve a comparar.",
        "Nothing was copied: the destination file has changed on the server since it was read. \
         Compare again.",
    ),
    ("No se pudo copiar: {error}", "Could not copy: {error}"),
    // --- Copias programadas de carpetas ------------------------------------
    ("🕘 Copias programadas", "🕘 Scheduled copies"),
    ("Copias programadas de carpetas", "Scheduled folder copies"),
    (
        "copiar una carpeta de un servidor a este equipo cada cierto tiempo",
        "copy a folder from a server to this computer every so often",
    ),
    (
        "Copian una carpeta de un servidor a este equipo (o al revés) cada cierto tiempo, solas, \
         con GodRemote abierto.",
        "They copy a folder from a server to this computer (or the other way round) every so \
         often, on their own, with GodRemote open.",
    ),
    ("🕘 Copias programadas…", "🕘 Scheduled copies…"),
    (
        "Copian una carpeta de un servidor a este equipo (o al revés) cada cierto tiempo, solas, \
         con GodRemote abierto. Son de esta máquina: no se sincronizan con tus otros equipos.",
        "They copy a folder from a server to this computer (or the other way round) every so \
         often, on their own, with GodRemote open. They belong to this computer: they are not \
         synced with your other computers.",
    ),
    ("➕ Nueva copia programada…", "➕ New scheduled copy…"),
    ("Nueva copia programada", "New scheduled copy"),
    ("Copia programada", "Scheduled copy"),
    ("Todavía no hay ninguna.", "There are none yet."),
    ("Todavía no se ha ejecutado.", "It has not run yet."),
    ("Ejecutarla cuando le toque", "Run it when it is due"),
    ("▶ Ejecutar ahora", "▶ Run now"),
    ("Última: {cuando} · {detalle}", "Last: {cuando} · {detalle}"),
    (
        "{host}:{remote} · {local} · {sentido}",
        "{host}:{remote} · {local} · {sentido}",
    ),
    (
        "equipo que ya no está en el árbol",
        "host that is no longer in the tree",
    ),
    (
        "Borra en el destino lo que ya no está en el origen.",
        "It deletes whatever is no longer in the source from the destination.",
    ),
    // --- El formulario de una tarea -----------------------------------------
    ("Carpeta del servidor", "Server folder"),
    ("Carpeta de este equipo", "Folder on this computer"),
    ("el de la carpeta del servidor", "that of the server folder"),
    ("Sentido", "Direction"),
    (
        "del servidor a este equipo",
        "from the server to this computer",
    ),
    (
        "de este equipo al servidor",
        "from this computer to the server",
    ),
    (
        "en los dos sentidos (gana el más reciente)",
        "both ways (the newer one wins)",
    ),
    ("Lo que sobra", "What is left over"),
    (
        "Borrar en el destino lo que ya no está en el origen",
        "Delete from the destination whatever is no longer in the source",
    ),
    (
        "En los dos sentidos no sobra nada: lo que falta en un lado se copia al otro",
        "Both ways nothing is left over: whatever is missing on one side is copied to the other",
    ),
    (" min", " min"),
    ("cada día", "every day"),
    ("cada {n} días", "every {n} days"),
    ("cada {n} h", "every {n} h"),
    ("cada {n} min", "every {n} min"),
    ("Falta el equipo", "The host is missing"),
    (
        "Falta la carpeta del servidor",
        "The server folder is missing",
    ),
    (
        "Falta la carpeta de este equipo",
        "The folder on this computer is missing",
    ),
    (
        "No caben más de {max} copias programadas",
        "There is no room for more than {max} scheduled copies",
    ),
    // --- Lo que pasa en cada pasada -----------------------------------------
    ("Copiando…", "Copying…"),
    (
        "Copia programada «{nombre}»: {detalle}",
        "Scheduled copy \"{nombre}\": {detalle}",
    ),
    ("no había nada que copiar", "there was nothing to copy"),
    (
        "Copia programada «{nombre}»: copiando {n} ficheros ({tamano})…",
        "Scheduled copy \"{nombre}\": copying {n} files ({tamano})…",
    ),
    (
        "{copiados} ficheros ({tamano}), {borrados} borrados, {fallidos} con error",
        "{copiados} files ({tamano}), {borrados} deleted, {fallidos} failed",
    ),
    ("cancelada", "cancelled"),
    ("se cortó la conexión", "the connection dropped"),
    (
        "una copia programada necesita SFTP",
        "a scheduled copy needs SFTP",
    ),
    (
        "el equipo ya no está en el árbol",
        "the host is no longer in the tree",
    ),
    (
        "falta una contraseña (¿está bloqueado el baúl?): no se ha copiado nada",
        "a password is missing (is the vault locked?): nothing was copied",
    ),
    (
        "hay que confirmar la clave del servidor: conéctate una vez a mano",
        "the server key has to be confirmed: connect once by hand",
    ),
];
