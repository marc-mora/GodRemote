//! (Véase `mod.rs`.) SFTP: quedarse sin conexión, volver sin perder el sitio y
//! los ficheros que se editan fuera mientras tanto.

pub(super) const T: super::Table = &[
    // --- La conexión caída y la vuelta -------------------------------------
    (
        "Reconectar los terminales y las pestañas SFTP que pierdan la conexión, hasta",
        "Reconnect terminals and SFTP tabs that lose their connection, up to",
    ),
    ("Reconectando…", "Reconnecting…"),
    (
        "Esperando a que vuelva su terminal",
        "Waiting for its terminal to come back",
    ),
    (
        "Hace falta escribir la contraseña o el código: pulsa «Reconectar»",
        "The password or code has to be typed: press “Reconnect”",
    ),
    (
        "La clave del servidor no es la que se conoce: pulsa «Reconectar» para verla y decidir",
        "The server's key is not the known one: press “Reconnect” to see it and decide",
    ),
    (
        "No hay conexión con el servidor: inténtalo otra vez cuando vuelva",
        "There is no connection to the server: try again when it is back",
    ),
    (
        "Ya no se puede abrir {wanted} ({error}): se enseña {shown}, la más cercana.",
        "{wanted} can no longer be opened ({error}): showing {shown}, the nearest one.",
    ),
    (
        "Al volver a conectar, el modo sudo se queda apagado: enciéndelo otra vez si lo necesitas.",
        "Sudo mode is off after reconnecting: turn it on again if you need it.",
    ),
    ("Repetir", "Repeat"),
    ("Repetir las que fallaron", "Repeat the failed ones"),
    (
        "Si en el destino se quedó un trozo, se puede reanudar donde se cortó",
        "If part of it was left at the destination, it can resume where it was cut off",
    ),
    // --- Los ficheros abiertos en el editor --------------------------------
    (
        "Se descargará al volver a conectar",
        "It will be downloaded after reconnecting",
    ),
    (
        "Guardado en este equipo: se subirá al volver a conectar",
        "Saved on this computer: it will be uploaded after reconnecting",
    ),
    (
        "Guardado en este equipo: para subirlo, enciende otra vez el modo sudo",
        "Saved on this computer: to upload it, turn sudo mode on again",
    ),
    (
        "Sin subir: ha cambiado también en el servidor",
        "Not uploaded: it has also changed on the server",
    ),
    (
        "Traído del servidor a las {time}: vuelve a cargarlo en el editor",
        "Fetched from the server at {time}: reload it in the editor",
    ),
    (
        "Dejar de vigilarlo y borrar la copia local (si tiene cambios sin subir, no se borra)",
        "Stop watching it and delete the local copy (kept if it has changes not uploaded)",
    ),
    (
        "Los cambios de «{name}» no se han subido: la copia se queda en {path}",
        "The changes to “{name}” have not been uploaded: the copy stays in {path}",
    ),
    // --- La pregunta cuando ha cambiado en los dos lados -------------------
    ("Decidir…", "Decide…"),
    (
        "Elegir con cuál de los dos te quedas",
        "Choose which of the two to keep",
    ),
    (
        "«{name}» ha cambiado en el servidor",
        "“{name}” has changed on the server",
    ),
    (
        "Alguien lo ha cambiado mientras lo editabas. Tus cambios no se han subido: elige con \
         cuál te quedas.",
        "Someone changed it while you were editing it. Your changes have not been uploaded: \
         choose which one to keep.",
    ),
    (
        "«{name}» ya no está en el servidor",
        "“{name}” is no longer on the server",
    ),
    (
        "Alguien lo ha borrado o lo ha cambiado de sitio mientras lo editabas. Tus cambios no se \
         han subido.",
        "Someone deleted or moved it while you were editing it. Your changes have not been \
         uploaded.",
    ),
    ("Tu copia", "Your copy"),
    ("En el servidor", "On the server"),
    ("Como estaba antes", "As it was before"),
    (
        "La última subida se cortó: lo que hay en el servidor puede ser un trozo de la tuya.",
        "The last upload was cut off: what is on the server may be part of yours.",
    ),
    ("Subir la mía", "Upload mine"),
    (
        "Lo que hay en el servidor se sustituye por tu copia",
        "What is on the server is replaced with your copy",
    ),
    ("Traer la del servidor", "Fetch the server's"),
    (
        "Tu copia se sustituye por lo que hay en el servidor: lo que has guardado se pierde",
        "Your copy is replaced with what is on the server: what you saved is lost",
    ),
    ("Comparar", "Compare"),
    (
        "Ver las diferencias en otra pestaña y decidir después",
        "See the differences in another tab and decide afterwards",
    ),
    ("Decidir luego", "Decide later"),
    (
        "No se toca nada: podrás decidirlo desde «En edición», abajo",
        "Nothing is touched: you can decide from “Being edited”, below",
    ),
    // --- Cerrar con cambios sin subir --------------------------------------
    (
        "Hay un fichero con cambios que no se han subido al servidor. Se queda guardado en este \
         equipo:",
        "There is a file with changes that have not been uploaded to the server. It stays on \
         this computer:",
    ),
    (
        "Hay {n} ficheros con cambios que no se han subido al servidor. Se quedan guardados en \
         este equipo:",
        "There are {n} files with changes that have not been uploaded to the server. They stay \
         on this computer:",
    ),
    (
        "Abre la carpeta en la que está la copia",
        "Opens the folder with the copy",
    ),
];
