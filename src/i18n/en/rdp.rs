//! (Véase `mod.rs`.)

pub(super) const T: super::Table = &[
    // Cambio de tamaño en caliente (ficha del equipo).
    (
        "Ajustar el escritorio al tamaño de la pestaña",
        "Resize the desktop to fit the tab",
    ),
    (
        "Cuando cambia el tamaño de la pestaña se pide al servidor otro tamaño de escritorio, sin \
         reconectar. Si el servidor no lo admite, la imagen se escala como hasta ahora.",
        "When the tab changes size, the server is asked for a new desktop size, without \
         reconnecting. If the server does not support it, the image is scaled as before.",
    ),
    // Ficheros por el portapapeles (cabecera de la pestaña y sesión).
    (
        "⬆ Copiar ficheros al portapapeles remoto…",
        "⬆ Copy files to the remote clipboard…",
    ),
    (
        "Elige ficheros de este equipo para pegarlos en el remoto con Ctrl+V (por ejemplo, en el Explorador de Windows). También puedes soltarlos sobre el escritorio remoto.",
        "Choose files on this computer to paste on the remote host with Ctrl+V (for example, in Windows File Explorer). You can also drop them onto the remote desktop.",
    ),
    (
        "Ficheros que copiar al portapapeles remoto",
        "Files to copy to the remote clipboard",
    ),
    (
        "⬇ Guardar el fichero copiado en el equipo remoto…",
        "⬇ Save the file copied on the remote host…",
    ),
    (
        "⬇ Guardar los {n} ficheros copiados en el equipo remoto…",
        "⬇ Save the {n} files copied on the remote host…",
    ),
    (
        "⬇ Guardar las carpetas copiadas en el equipo remoto…",
        "⬇ Save the folders copied on the remote host…",
    ),
    (
        "{size} en total. Elige la carpeta de destino: nada se sobrescribe sin preguntar.",
        "{size} in total. Choose the destination folder: nothing is overwritten without asking.",
    ),
    (
        "Se han cambiado {n} nombres que no valían en este equipo.",
        "{n} names that are not valid on this computer were changed.",
    ),
    ("…y {n} más", "…and {n} more"),
    (
        "Carpeta donde guardar los ficheros",
        "Folder to save the files in",
    ),
    ("⬇ {done} de {total}", "⬇ {done} of {total}"),
    (
        "Fichero {n} de {count}: {name}",
        "File {n} of {count}: {name}",
    ),
    (
        "Cancela la descarga (el fichero que esté a medias se borra)",
        "Cancels the download (a partly downloaded file is deleted)",
    ),
    ("Algunos ficheros ya existen", "Some files already exist"),
    (
        "En {folder} ya hay un fichero con el mismo nombre que uno de los copiados:",
        "{folder} already has a file with the same name as one of the copied ones:",
    ),
    (
        "En {folder} ya hay {n} ficheros con el mismo nombre que los copiados:",
        "{folder} already has {n} files with the same names as the copied ones:",
    ),
    (
        "Los ficheros que ya existen se sustituyen por los copiados",
        "The existing files are replaced with the copied ones",
    ),
    (
        "Se guardan solo los que no existen; los demás no se tocan",
        "Only the files that do not exist are saved; the others are left untouched",
    ),
    (
        "⬆ Suelta los ficheros para copiarlos al portapapeles remoto; después, pégalos allí con Ctrl+V",
        "⬆ Drop the files to copy them to the remote clipboard, then paste them there with Ctrl+V",
    ),
    (
        "1 fichero copiado al portapapeles remoto: pégalo allí con Ctrl+V (por ejemplo, en el Explorador de Windows).",
        "1 file copied to the remote clipboard: paste it there with Ctrl+V (for example, in Windows File Explorer).",
    ),
    (
        "{n} ficheros copiados al portapapeles remoto: pégalos allí con Ctrl+V (por ejemplo, en el Explorador de Windows).",
        "{n} files copied to the remote clipboard: paste them there with Ctrl+V (for example, in Windows File Explorer).",
    ),
    (
        "Se han dejado fuera {skipped} (enlaces o nombres demasiado largos).",
        "{skipped} were left out (links or names that are too long).",
    ),
    (
        "No hay ficheros que se puedan ofrecer",
        "There are no files that can be offered",
    ),
    (
        "Demasiados ficheros (como mucho se admiten {max})",
        "Too many files (at most {max} are allowed)",
    ),
    (
        "Demasiados niveles de carpetas en {path}",
        "Too many folder levels in {path}",
    ),
    (
        "No se pudo leer {path}: {error}",
        "Could not read {path}: {error}",
    ),
    (
        "No se pudieron ofrecer los ficheros: {error}",
        "Could not offer the files: {error}",
    ),
    (
        "El equipo remoto no aceptó los ficheros ofrecidos",
        "The remote host did not accept the offered files",
    ),
    (
        "Este servidor no admite ficheros en el portapapeles",
        "This server does not support files on the clipboard",
    ),
    (
        "El equipo remoto ha copiado demasiados ficheros ({count}; como mucho se admiten {max})",
        "The remote host copied too many files ({count}; at most {max} are allowed)",
    ),
    (
        "Lo copiado en el equipo remoto ha cambiado: vuelve a intentarlo",
        "What was copied on the remote host has changed: try again",
    ),
    (
        "Ya hay una descarga en curso",
        "A download is already in progress",
    ),
    (
        "La carpeta {folder} no existe o no es una carpeta",
        "The folder {folder} does not exist or is not a folder",
    ),
    (
        "Lo copiado en el equipo remoto ocupa demasiado ({size}; como mucho {max})",
        "What was copied on the remote host is too large ({size}; at most {max})",
    ),
    (
        "Nombre de fichero no válido: {name}",
        "Invalid file name: {name}",
    ),
    ("Ruta no válida: {path}", "Invalid path: {path}"),
    (
        "No se pudo escribir {path}: {error}",
        "Could not write {path}: {error}",
    ),
    (
        "No se pudo crear la carpeta {path}: {error}",
        "Could not create the folder {path}: {error}",
    ),
    (
        "{path} ya existe y es una carpeta",
        "{path} already exists and is a folder",
    ),
    (
        "{path} ya existe y no es una carpeta",
        "{path} already exists and is not a folder",
    ),
    (
        "{path} queda fuera de la carpeta elegida",
        "{path} is outside the chosen folder",
    ),
    (
        "El equipo remoto no entregó {name} (¿se ha borrado o ha cambiado lo copiado?)",
        "The remote host did not deliver {name} (was it deleted, or did the copied content change?)",
    ),
    (
        "El equipo remoto dio un tamaño no válido para {name}",
        "The remote host gave an invalid size for {name}",
    ),
    (
        "El equipo remoto envió más datos de los pedidos para {name}",
        "The remote host sent more data than requested for {name}",
    ),
    (
        "El equipo remoto dejó de enviar {name} antes de completarlo",
        "The remote host stopped sending {name} before it was complete",
    ),
    (
        "No se pudo pedir un fichero al equipo remoto ({error}); la descarga en {folder} se ha detenido",
        "Could not request a file from the remote host ({error}); the download to {folder} has stopped",
    ),
    ("Descarga cancelada", "Download cancelled"),
    (
        "Se ha guardado 1 fichero en {folder}.",
        "1 file was saved in {folder}.",
    ),
    (
        "Se han guardado {n} ficheros en {folder}.",
        "{n} files were saved in {folder}.",
    ),
    (
        "No se ha guardado ningún fichero en {folder}",
        "No files were saved in {folder}",
    ),
    (
        "1 ya existía y se ha dejado como estaba.",
        "1 already existed and was left as it was.",
    ),
    (
        "{n} ya existían y se han dejado como estaban.",
        "{n} already existed and were left as they were.",
    ),
    // Sonido del equipo remoto.
    (
        "Reproducir el sonido del equipo remoto",
        "Play the sound of the remote host",
    ),
    (
        "Se oye por la salida de audio de este equipo. Si no hay ninguna, se avisa y la sesión sigue sin sonido.",
        "It plays through the audio output of this computer. If there is none, you are told and the session continues without sound.",
    ),
    (
        "🔇 Sin sonido: no se pudo abrir la salida de audio de este equipo ({error})",
        "🔇 No sound: could not open the audio output of this computer ({error})",
    ),
    ("error interno", "internal error"),
    (
        "la salida de audio no respondió",
        "the audio output did not respond",
    ),
    ("no hay ninguna salida de audio", "there is no audio output"),
    (
        "formato de salida no admitido ({channels} canales a {rate} Hz)",
        "unsupported output format ({channels} channels at {rate} Hz)",
    ),
    (
        "formato de muestras no admitido ({format})",
        "unsupported sample format ({format})",
    ),
    // Botones abreviados (cabecera estrecha).
    ("⬇ Guardar las carpetas…", "⬇ Save the folders…"),
    ("⬇ Guardar el fichero…", "⬇ Save the file…"),
    ("⬇ Guardar {n} ficheros…", "⬇ Save {n} files…"),
    ("⬆ Copiar ficheros…", "⬆ Copy files…"),
    (
        "Se ha cambiado 1 nombre que no valía en este equipo.",
        "1 name that is not valid on this computer was changed.",
    ),
];
