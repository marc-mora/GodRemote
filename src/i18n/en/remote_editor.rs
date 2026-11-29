//! Editor de ficheros remotos: la pestaña del editor, su carga y guardado
//! por SFTP y sus enganches en la paleta y el explorador SFTP. (Véase
//! `mod.rs`.)

pub(super) const T: super::Table = &[
    // --- Cargar y guardar (`src/remote_edit.rs`) ---
    ("LF y CRLF mezclados", "mixed LF and CRLF"),
    (
        "ocupa {size} y el editor integrado admite hasta {max}",
        "it takes up {size} and the built-in editor accepts up to {max}",
    ),
    (
        "ocupa más de {max}, el máximo del editor integrado",
        "it takes up more than {max}, the maximum for the built-in editor",
    ),
    (
        "no es un fichero de texto (contiene bytes nulos)",
        "it is not a text file (it contains null bytes)",
    ),
    ("no es texto en UTF-8", "it is not UTF-8 text"),
    (
        "tiene una línea de {len} caracteres y el editor integrado admite hasta {max}",
        "it has a line of {len} characters and the built-in editor accepts up to {max}",
    ),
    (
        "Es una carpeta, no un fichero",
        "It is a folder, not a file",
    ),
    (
        "No es un fichero normal (dispositivo, tubería…)",
        "It is not a regular file (device, pipe…)",
    ),
    (
        "No se puede abrir aquí: {why}. Ábrelo con «📝 Editar» en el explorador SFTP, que usa \
         el editor de este equipo.",
        "It can't be opened here: {why}. Open it with “📝 Edit” in the SFTP browser, which \
         uses this computer's editor.",
    ),
    ("tabuladores", "tabs"),
    ("{n} espacios", "{n} spaces"),
    ("Sin resaltado", "No highlighting"),
    ("Genérico (# y //)", "Generic (# and //)"),
    ("permiso denegado", "permission denied"),
    ("leyendo el fichero", "reading the file"),
    (
        "no se puede crear un fichero temporal en su carpeta ({error})",
        "a temporary file can't be created in its folder ({error})",
    ),
    (
        "es de otro usuario y un fichero nuevo no conservaría su dueño",
        "it belongs to another user and a new file would not keep its owner",
    ),
    (
        "escribiendo el fichero temporal",
        "writing the temporary file",
    ),
    (
        "no se pueden poner sus permisos a un fichero nuevo ({error})",
        "its permissions can't be set on a new file ({error})",
    ),
    (
        "el servidor no sabe renombrar sobre un fichero que ya existe",
        "the server can't rename over an existing file",
    ),
    (
        "el servidor no deja renombrar sobre él ({error})",
        "the server doesn't allow renaming over it ({error})",
    ),
    (
        "no tienes permiso para escribir en este fichero",
        "you don't have permission to write to this file",
    ),
    (
        "se cortó al sobrescribir el fichero: en el servidor puede haber quedado incompleto \
         (el texto sigue aquí; vuelve a guardar)",
        "the connection broke while overwriting the file: it may be incomplete on the server \
         (the text is still here; save again)",
    ),
    (
        "La conexión de la pestaña de origen se ha cerrado",
        "The connection of the tab it was opened from has closed",
    ),
    (
        "La conexión no responde",
        "The connection is not responding",
    ),
    // --- La pestaña del editor (`src/ui/text_editor.rs`) ---
    ("No hay cambios que guardar", "There are no changes to save"),
    ("Recargado del servidor", "Reloaded from the server"),
    (
        "El fichero mezcla finales de línea LF y CRLF: se conservan como están",
        "The file mixes LF and CRLF line endings: they are kept as they are",
    ),
    ("No se pudo recargar: {error}", "Could not reload: {error}"),
    (
        "Guardado sobrescribiendo el fichero, sin sustituirlo por uno nuevo: {why}",
        "Saved by overwriting the file instead of replacing it with a new one: {why}",
    ),
    ("No se pudo abrir {path}", "Could not open {path}"),
    ("⟳ Reintentar", "⟳ Retry"),
    (
        "Guardar una copia en este equipo…",
        "Save a copy on this computer…",
    ),
    (
        "Escribe el texto, tal como está ahora, en un fichero de este equipo",
        "Writes the text, as it is now, to a file on this computer",
    ),
    ("Ir a línea…", "Go to line…"),
    ("🔍 Buscar", "🔍 Find"),
    ("⟳ Recargar", "⟳ Reload"),
    (
        "Volver a leer el fichero del servidor",
        "Read the file from the server again",
    ),
    ("💾 Guardar", "💾 Save"),
    ("Guardando…", "Saving…"),
    ("Recargando…", "Reloading…"),
    ("Modificado", "Modified"),
    ("Guardado a las {time}", "Saved at {time}"),
    ("Sin cambios", "No changes"),
    ("Ir a la línea:", "Go to line:"),
    ("línea[:columna]", "line[:column]"),
    ("Ir", "Go"),
    ("Buscar:", "Find:"),
    ("Anterior (Mayús+Intro)", "Previous (Shift+Enter)"),
    ("Siguiente (Intro)", "Next (Enter)"),
    ("Sin coincidencias", "No matches"),
    ("{n} de más de {total}", "{n} of more than {total}"),
    ("{n} de {total}", "{n} of {total}"),
    ("más de {total} coincidencias", "more than {total} matches"),
    ("1 coincidencia", "1 match"),
    ("{total} coincidencias", "{total} matches"),
    ("Mayúsculas", "Match case"),
    (
        "Distinguir mayúsculas de minúsculas",
        "Tell uppercase from lowercase",
    ),
    ("Reemplazar", "Replace"),
    ("Reemplazar por:", "Replace with:"),
    (
        "Sustituye la coincidencia actual y pasa a la siguiente",
        "Replaces the current match and moves to the next one",
    ),
    ("Reemplazar todo", "Replace all"),
    ("1 coincidencia reemplazada", "1 match replaced"),
    ("{n} coincidencias reemplazadas", "{n} matches replaced"),
    ("No se pudo guardar: {error}", "Could not save: {error}"),
    (
        "El texto sigue aquí: se puede reintentar (se volverá a conectar) o guardar una copia \
         en este equipo.",
        "The text is still here: you can retry (it will reconnect) or save a copy on this \
         computer.",
    ),
    ("Lín. {line}, col. {column}", "Ln {line}, col {column}"),
    ("1 línea", "1 line"),
    ("{n} líneas", "{n} lines"),
    ("UTF-8 con BOM", "UTF-8 with BOM"),
    (
        "Los finales de línea se conservan como están; las líneas nuevas llevan LF",
        "Line endings are kept as they are; new lines get LF",
    ),
    ("Resaltado:", "Highlighting:"),
    ("Lo que inserta la tecla Tab", "What the Tab key inserts"),
    ("Sangría:", "Indentation:"),
    ("{size}, del {date}", "{size}, modified {date}"),
    (
        "El fichero ha cambiado en el servidor",
        "The file has changed on the server",
    ),
    (
        "Ya no es el que se cargó: alguien lo ha modificado mientras lo editabas.",
        "It is no longer the one that was loaded: someone changed it while you were editing.",
    ),
    ("Ahora: {now}", "Now: {now}"),
    ("Al cargarlo: {then}", "When loaded: {then}"),
    (
        "Ya no existe: lo han borrado o le han cambiado el nombre.",
        "It no longer exists: it has been deleted or renamed.",
    ),
    ("Sobrescribir", "Overwrite"),
    (
        "Guardar mi texto encima de lo que hay en el servidor",
        "Save my text over what is on the server",
    ),
    ("Recargar", "Reload"),
    (
        "Cargar lo que hay en el servidor; mis cambios se pierden",
        "Load what is on the server; my changes are lost",
    ),
    ("¿Recargar «{name}»?", "Reload “{name}”?"),
    (
        "Se volverá a leer del servidor y se perderán los cambios que no has guardado.",
        "It will be read from the server again and the changes you haven't saved will be lost.",
    ),
    (
        "Guardar una copia en este equipo",
        "Save a copy on this computer",
    ),
    ("Copia guardada en {path}", "Copy saved to {path}"),
    (
        "No se pudo guardar la copia en {path}: {error}",
        "Could not save the copy to {path}: {error}",
    ),
    // --- Abrir y cerrar (`src/ui/text_editor.rs`, enganches) ---
    ("Escribe la ruta de un fichero", "Type the path of a file"),
    ("Editar un fichero remoto", "Edit a remote file"),
    (
        "Ruta completa del fichero, o relativa a la carpeta personal (~/…).",
        "Full path of the file, or relative to the home folder (~/…).",
    ),
    (
        "«{title}» tiene cambios sin guardar",
        "“{title}” has unsaved changes",
    ),
    (
        "Si no los guardas, se perderán.",
        "If you don't save them, they will be lost.",
    ),
    (
        "Hay {n} ficheros con cambios sin guardar",
        "There are {n} files with unsaved changes",
    ),
    ("Guardar todos", "Save all"),
    ("Descartar todos", "Discard all"),
    ("Cerrar sin guardar", "Close without saving"),
    // --- Paleta de órdenes (`src/ui/mod.rs`) y explorador SFTP ---
    ("Editar un fichero remoto…", "Edit a remote file…"),
    (
        "en una pestaña, sin editor local",
        "in a tab, without a local editor",
    ),
    ("📝 Editar aquí", "📝 Edit here"),
];
