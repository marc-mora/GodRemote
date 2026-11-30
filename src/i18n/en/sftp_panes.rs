//! (Véase `mod.rs`.) Explorador de ficheros: el panel izquierdo con otro
//! servidor y las copias de servidor a servidor entre los dos paneles.

pub(super) const T: super::Table = &[
    // --- El selector del panel izquierdo -----------------------------------
    ("Panel izquierdo", "Left pane"),
    (
        "Este equipo u otro servidor guardado. Entre dos servidores, lo que pases de un panel a otro se copia de servidor a servidor, a través de este equipo.",
        "This computer or another saved server. Between two servers, whatever you move from one pane to the other is copied from server to server, through this computer.",
    ),
    (
        "Hay copias en marcha con el servidor de la izquierda ({n}): si cambias, se cancelan.",
        "There are copies running with the server on the left ({n}): if you switch, they are cancelled.",
    ),
    ("Buscar equipo…", "Search host…"),
    ("Leyendo los equipos guardados…", "Reading the saved hosts…"),
    ("Todos los equipos", "All hosts"),
    (
        "No hay equipos SSH, SFTP ni FTP guardados.",
        "There are no saved SSH, SFTP or FTP hosts.",
    ),
    ("Ningún equipo coincide.", "No host matches."),
    (
        "Pulsa para enseñar aquí otro servidor guardado y copiar entre los dos servidores",
        "Click to show another saved server here and copy between the two servers",
    ),
    (
        "{detail} · {protocol}. Pulsa para volver a este equipo o elegir otro servidor",
        "{detail} · {protocol}. Click to go back to this computer or choose another server",
    ),
    (
        "Elige el servidor de destino. Se abrirá a la izquierda: ve a la carpeta de destino y pulsa «⬅ Copiar» (o arrastra los ficheros).",
        "Choose the destination server. It opens on the left: go to the destination folder and press \"⬅ Copy\" (or drag the files).",
    ),
    ("Conexión cerrada.", "Connection closed."),
    ("Volver a este equipo", "Back to this computer"),
    (
        "Ese equipo no se puede abrir en el explorador",
        "That host cannot be opened in the file browser",
    ),
    // --- Copiar entre los dos paneles -------------------------------------
    ("⬅ Copiar", "⬅ Copy"),
    ("Copiar ➡", "Copy ➡"),
    (
        "Copiar la selección a la carpeta que se ve en {host}, a la izquierda: los datos pasan por este equipo sin guardarse en el disco",
        "Copy the selection to the folder shown on {host}, on the left: the data passes through this computer without being stored on disk",
    ),
    (
        "Copiar la selección a la carpeta que se ve en {host}, a la derecha: los datos pasan por este equipo sin guardarse en el disco",
        "Copy the selection to the folder shown on {host}, on the right: the data passes through this computer without being stored on disk",
    ),
    ("{n} elementos", "{n} items"),
    (
        "Los dos servidores tienen que estar conectados para copiar",
        "Both servers must be connected to copy",
    ),
    ("el servidor", "the server"),
    (
        "El otro panel ya no está conectado",
        "The other pane is no longer connected",
    ),
    (
        "Comparar y sincronizar son entre este equipo y el servidor de la derecha: vuelve a «Este equipo» para usarlos. Entre dos servidores, copia con los botones, el menú o arrastrando.",
        "Compare and sync work between this computer and the server on the right: switch back to \"This computer\" to use them. Between two servers, copy with the buttons, the menu or by dragging.",
    ),
    // --- Ordenar y filtrar las listas ---------------------------------------
    ("Tamaño", "Size"),
    ("Fecha", "Date"),
    (
        "Ordenar por esta columna; otra vez, al revés",
        "Sort by this column; again, in reverse",
    ),
    ("Quitar el filtro", "Clear the filter"),
    // --- Lo que se hace en un panel con otro servidor ----------------------
    ("En {host}:", "On {host}:"),
    (
        "Se eliminarán definitivamente {count} elemento(s) de {host}:",
        "{count} item(s) will be permanently deleted from {host}:",
    ),
    (
        "Izquierda: {left} ({detail}, {protocol})\nDerecha: {right}\nArrastra para cambiarla de sitio; doble clic para renombrarla",
        "Left: {left} ({detail}, {protocol})\nRight: {right}\nDrag to move it; double-click to rename it",
    ),
];
