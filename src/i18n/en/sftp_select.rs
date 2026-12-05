//! (Véase `mod.rs`.) SFTP: seleccionar con el ratón, errores detallados y sudo.

pub(super) const T: super::Table = &[
    // --- Qué ha fallado -------------------------------------------------
    ("Qué ha fallado", "What went wrong"),
    ("{n} sin terminar", "{n} unfinished"),
    (
        "Copiar la lista al portapapeles",
        "Copy the list to the clipboard",
    ),
    (
        "Púlsalo para ver la lista entera",
        "Click it to see the whole list",
    ),
    ("1 con error: {motivo}", "1 failed: {motivo}"),
    ("No se han podido eliminar:", "Could not be deleted:"),
    ("No se ha eliminado nada", "Nothing was deleted"),
    ("Eliminado {n} elemento", "{n} item deleted"),
    ("Eliminados {n} elementos", "{n} items deleted"),
    // --- Modo sudo ------------------------------------------------------
    ("sudo", "sudo"),
    ("⚠ sudo", "⚠ sudo"),
    ("⚠ con sudo", "⚠ with sudo"),
    ("Apagar el modo sudo", "Turn off sudo mode"),
    ("Preguntando a sudo…", "Asking sudo…"),
    (
        "Ver y tocar el servidor con permisos de root: se abre otro sftp-server con sudo por la \
         misma conexión. Mientras está encendido, TODO lo que haga este panel (listar, leer, \
         escribir, borrar, renombrar, permisos y las transferencias) va con sudo.",
        "See and change the server with root permissions: another sftp-server is started with \
         sudo over the same connection. While it is on, EVERYTHING this pane does (listing, \
         reading, writing, deleting, renaming, permissions and transfers) goes through sudo.",
    ),
    (
        "Este panel está viendo el servidor como root: cuidado con lo que se borra o se cambia.",
        "This pane is seeing the server as root: be careful with what you delete or change.",
    ),
    (
        "No se ha podido usar sudo: {error}",
        "Could not use sudo: {error}",
    ),
    ("Contraseña de sudo", "sudo password"),
    (
        "La contraseña de sudo no vale",
        "The sudo password is not valid",
    ),
    (
        "La contraseña de sudo no vale: {detalle}",
        "The sudo password is not valid: {detalle}",
    ),
    (
        "sudo pide la contraseña para abrir el servidor con permisos de root. No se guarda: se \
         usa para abrir la sesión y se olvida.",
        "sudo asks for the password to open the server with root permissions. It is not saved: \
         it is used to open the session and then forgotten.",
    ),
    (
        "No se ha encontrado el sftp-server de OpenSSH en el equipo: sin él no se puede abrir \
         una sesión del explorador con sudo",
        "OpenSSH's sftp-server was not found on the host: without it the file browser cannot \
         open a session with sudo",
    ),
    ("No se pudo lanzar sudo", "Could not start sudo"),
    (
        "No se pudo mandar la contraseña a sudo",
        "Could not send the password to sudo",
    ),
    (
        "sudo no dejó abrir el sftp-server",
        "sudo did not allow starting sftp-server",
    ),
    (
        "sudo no contestó en {secs} s",
        "sudo did not answer within {secs} s",
    ),
];
