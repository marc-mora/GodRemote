//! (Véase `mod.rs`.) SFTP: copiar de un servidor a otro, comparar carpetas
//! y marcadores.

pub(super) const T: super::Table = &[
    // --- Copiar de un servidor a otro ------------------------------------
    ("🔀 Copiar a otro servidor…", "🔀 Copy to another server…"),
    (
        "Copiar la selección a otro servidor: a otra pestaña SFTP abierta o a un equipo guardado. Los datos pasan por este equipo sin guardarse en el disco",
        "Copy the selection to another server: to another open SFTP tab or to a saved host. The data passes through this computer without being stored on disk",
    ),
    ("Copiar a otro servidor", "Copy to another server"),
    (
        "{first}, {second} y {rest} más",
        "{first}, {second} and {rest} more",
    ),
    ("Destino:", "Destination:"),
    ("Buscar equipo o pestaña…", "Search host or tab…"),
    ("Pestañas SFTP abiertas", "Open SFTP tabs"),
    (
        "Equipos guardados (se conecta para la copia)",
        "Saved hosts (connects for the copy)",
    ),
    (
        "No hay otras pestañas SFTP abiertas ni equipos SSH guardados.",
        "There are no other open SFTP tabs and no saved SSH hosts.",
    ),
    ("Carpeta de destino:", "Destination folder:"),
    ("Marcadores del destino", "Bookmarks of the destination"),
    (
        "Los datos pasan por este equipo en flujo, sin guardarse en el disco, sobre la conexión que ya tiene esa pestaña.",
        "The data streams through this computer, without being stored on disk, over the connection that tab already has.",
    ),
    (
        "Se conectará a ese equipo solo para la copia. Los datos pasan por este equipo en flujo, sin guardarse en el disco.",
        "It will connect to that host just for the copy. The data streams through this computer without being stored on disk.",
    ),
    ("{name} ➡ {host}", "{name} ➡ {host}"),
    ("{n} elementos ➡ {host}", "{n} items ➡ {host}"),
    ("No se ha copiado nada", "Nothing was copied"),
    ("{n} con error", "{n} failed"),
    ("{n} con errores", "{n} failed"),
    ("No se han podido copiar:", "Could not be copied:"),
    ("…y {n} más", "…and {n} more"),
    (
        "La pestaña de destino ya no está abierta o no está conectada",
        "The destination tab is no longer open or not connected",
    ),
    (
        "Ese equipo ya no está en el árbol",
        "That host is no longer in the tree",
    ),
    (
        "La pestaña de destino ya no está conectada",
        "The destination tab is no longer connected",
    ),
    (
        "No se pudo conectar con {host}",
        "Could not connect to {host}",
    ),
    ("se ha perdido la conexión", "the connection was lost"),
    (
        "Falta la carpeta de destino",
        "The destination folder is missing",
    ),
    (
        "La carpeta de destino {path} no existe",
        "The destination folder {path} does not exist",
    ),
    ("{path} no es una carpeta", "{path} is not a folder"),
    (
        "Nombre que no se puede copiar: {name}",
        "Name that cannot be copied: {name}",
    ),
    (
        "no es un fichero normal ni una carpeta",
        "is neither a regular file nor a folder",
    ),
    (
        "Más de {max} niveles de carpetas: no se copia lo de dentro",
        "More than {max} levels of folders: its contents are not copied",
    ),
    (
        "en el destino ya hay una carpeta con ese nombre",
        "there is already a folder with that name in the destination",
    ),
    (
        "en el destino es un enlace simbólico: no se sigue",
        "it is a symbolic link in the destination: not followed",
    ),
    (
        "en el destino es un fichero especial",
        "it is a special file in the destination",
    ),
    ("copiando a {path}", "copying to {path}"),
    // --- Comparar carpetas ------------------------------------------------
    ("Comparar…", "Compare…"),
    (
        "Solo comparar esta carpeta con la del servidor, con sus subcarpetas: qué está en un solo lado, qué es distinto y qué es igual",
        "Just compare this folder with the server's, including subfolders: what is on one side only, what differs and what is identical",
    ),
    ("Comparar carpetas", "Compare folders"),
    ("✖ Cerrar la comparación", "✖ Close the comparison"),
    ("⟳ Volver a comparar", "⟳ Compare again"),
    ("Solo en local ({n})", "Local only ({n})"),
    ("Solo en el servidor ({n})", "On the server only ({n})"),
    ("Distintos ({n})", "Different ({n})"),
    ("Iguales ({n})", "Identical ({n})"),
    ("No se comparan ({n})", "Not compared ({n})"),
    ("Lista", "List"),
    ("Árbol", "Tree"),
    ("Filtrar por nombre…", "Filter by name…"),
    (
        "Comparar también el contenido (SHA-256)",
        "Also compare the contents (SHA-256)",
    ),
    (
        "Calcula la suma de los ficheros que están en los dos lados con el mismo tamaño: aquí leyéndolos y en el servidor con sha256sum. Con ficheros grandes puede tardar; se puede cancelar.",
        "Computes the checksum of the files that are on both sides with the same size: here by reading them and on the server with sha256sum. With large files it may take a while; it can be cancelled.",
    ),
    (
        "No hay ficheros del mismo tamaño en los dos lados: no hace falta mirar el contenido.",
        "There are no files of the same size on both sides: no need to look at the contents.",
    ),
    (
        "Por los límites ({max} ficheros, {size} por lado), {n} ficheros se quedan sin comparar por contenido.",
        "Because of the limits ({max} files, {size} per side), {n} files are not compared by contents.",
    ),
    (
        "Comparación del contenido cancelada",
        "Contents comparison cancelled",
    ),
    (
        "No se pudo comparar el contenido: {error}",
        "Could not compare the contents: {error}",
    ),
    (
        "el servidor no tiene sha256sum o no deja ejecutar órdenes: se compara solo por tamaño y fecha",
        "the server has no sha256sum or does not allow running commands: compared by size and date only",
    ),
    ("{why} ({error})", "{why} ({error})"),
    (
        "no se pudo leer en el servidor",
        "could not be read on the server",
    ),
    (
        "la orden del servidor ha escrito demasiado",
        "the command on the server wrote too much",
    ),
    ("Las dos carpetas están vacías.", "Both folders are empty."),
    (
        "Nada que enseñar con estos filtros.",
        "Nothing to show with these filters.",
    ),
    ("Servidor:", "Server:"),
    ("Contenido:", "Contents:"),
    ("el mismo (SHA-256)", "the same (SHA-256)"),
    ("distinto (SHA-256)", "different (SHA-256)"),
    ("no se sabe: {why}", "unknown: {why}"),
    ("no está", "not there"),
    (
        "fichero en un lado y carpeta en el otro",
        "file on one side and folder on the other",
    ),
    (
        "enlace o fichero especial: no se compara",
        "link or special file: not compared",
    ),
    ("igual (mismo contenido)", "identical (same contents)"),
    (
        "mismo tamaño y fecha, distinto contenido",
        "same size and date, different contents",
    ),
    (
        "mismo contenido, distinta fecha",
        "same contents, different date",
    ),
    (
        "misma fecha y distinto tamaño",
        "same date and different size",
    ),
    (
        "⬆ Copiar al servidor lo que falta o difiere ({n})",
        "⬆ Copy what is missing or different to the server ({n})",
    ),
    (
        "⬇ Copiar a local lo que falta o difiere ({n})",
        "⬇ Copy what is missing or different to local ({n})",
    ),
    ("⬆ Sustituir en el servidor", "⬆ Replace on the server"),
    ("⬆ Copiar al servidor", "⬆ Copy to the server"),
    ("⬇ Sustituir en local", "⬇ Replace locally"),
    ("⬇ Copiar a local", "⬇ Copy to local"),
    ("Copiar {path} al servidor", "Copy {path} to the server"),
    ("Copiar {path} a local", "Copy {path} to local"),
    // --- Marcadores ---------------------------------------------------------
    ("Marcar esta carpeta", "Bookmark this folder"),
    (
        "Carpeta marcada: cambiar el nombre del marcador o quitarlo",
        "Bookmarked folder: rename the bookmark or remove it",
    ),
    (
        "Sin marcadores: ⭐ marca la carpeta que estás viendo",
        "No bookmarks: ⭐ bookmarks the folder you are viewing",
    ),
    ("Cambiar el nombre", "Rename"),
    ("Quitar el marcador", "Remove the bookmark"),
    ("Marcadores de este servidor", "Bookmarks of this server"),
    (
        "Marcadores de las carpetas de este equipo",
        "Bookmarks of folders on this computer",
    ),
    ("Marcador", "Bookmark"),
    ("Carpeta del servidor:", "Server folder:"),
    ("Carpeta de este equipo:", "Folder on this computer:"),
    ("Nombre (opcional):", "Name (optional):"),
    (
        "Sin nombre, se enseña la ruta",
        "Without a name, the path is shown",
    ),
    (
        "Esa ruta no se puede guardar como marcador (vacía, demasiado larga o con caracteres de control)",
        "That path cannot be saved as a bookmark (empty, too long or with control characters)",
    ),
    (
        "No caben más marcadores: quita alguno antes de añadir otro",
        "No room for more bookmarks: remove one before adding another",
    ),
    (
        "Es un equipo de una carpeta compartida: sus marcadores son los que publica quien la comparte",
        "This host is in a shared folder: its bookmarks are the ones published by whoever shares it",
    ),
    (
        "Solo se guardan marcadores de los equipos del árbol, y esta conexión no está guardada",
        "Bookmarks are only saved for hosts in the tree, and this connection is not saved",
    ),
    ("marcadores", "bookmarks"),
];
