//! (Véase `mod.rs`.) Editar, seguir y comparar ficheros como root.

pub(super) const T: super::Table = &[
    // --- El modo sudo del explorador ---
    (
        "Ver y tocar el servidor con permisos de root: se abre otro sftp-server con sudo por la \
         misma conexión. Mientras está encendido, TODO lo que haga este panel (listar, leer, \
         escribir, borrar, renombrar, permisos y las transferencias) va con sudo, y lo que abras \
         desde él para editarlo aquí, seguirlo o compararlo se abre como root.",
        "See and change the server with root permissions: another sftp-server is started with \
         sudo over the same connection. While it is on, EVERYTHING this pane does (listing, \
         reading, writing, deleting, renaming, permissions and transfers) goes through sudo, and \
         whatever you open from it to edit it here, follow it or compare it is opened as root.",
    ),
    // --- La marca y la pestaña ---
    ("⚠ como root", "⚠ as root"),
    (
        "Este fichero está abierto con permisos de root, porque se abrió desde un explorador con \
         el modo sudo encendido.",
        "This file is open with root permissions, because it was opened from a file browser with \
         sudo mode on.",
    ),
    ("Como root: {fichero}", "As root: {fichero}"),
    // --- Abrir la sesión de root ---
    ("Abriendo como root…", "Opening as root…"),
    (
        "sudo pide la contraseña para abrir como root {path}, en {host}. No se guarda: se usa \
         para abrir la sesión y se olvida.",
        "sudo asks for the password to open {path} as root, on {host}. It is not saved: it is \
         used to open the session and then forgotten.",
    ),
    // --- Se acaba la sesión de root ---
    (
        "Se ha apagado el modo sudo del explorador",
        "Sudo mode was turned off in the file browser",
    ),
    (
        "El servidor ha cerrado la sesión de root",
        "The server closed the root session",
    ),
    (
        "{why}, y este fichero estaba abierto como root. Lo que hayas escrito sigue aquí: al \
         guardar se vuelve a pedir permiso a sudo.",
        "{why}, and this file was open as root. Whatever you have written is still here: saving \
         asks sudo for permission again.",
    ),
    (
        "{why}, y «{fichero}» estaba abierto como root. Al copiar en él se vuelve a pedir permiso \
         a sudo.",
        "{why}, and “{fichero}” was open as root. Copying into it asks sudo for permission again.",
    ),
    // --- Guardar ---
    (
        "ahora esa ruta es un enlace a {real}: ábrela otra vez para editar ese fichero",
        "that path is now a link to {real}: open it again to edit that file",
    ),
    (
        "ni root puede escribir en este fichero: suele ser que está protegido contra cambios \
         (chattr +i)",
        "not even root can write to this file: it is usually protected against changes (chattr +i)",
    ),
    (
        "no se puede cambiar de una vez ({why}), y a medias no se deja un fichero de root. El del \
         servidor sigue como estaba.",
        "it cannot be replaced in one go ({why}), and a root file is never left half written. The \
         one on the server is still as it was.",
    ),
    (
        "el fichero temporal no ha quedado como debía",
        "the temporary file did not end up as it should",
    ),
    (
        "Guardado, pero puede haber perdido su contexto de SELinux ({why}). Si un servicio deja \
         de leerlo, «restorecon» se lo devuelve.",
        "Saved, but it may have lost its SELinux context ({why}). If a service stops reading it, \
         “restorecon” gives it back.",
    ),
    (
        "Guardado, pero sin alguno de sus atributos extendidos: {why}",
        "Saved, but without some of its extended attributes: {why}",
    ),
    (
        "su ruta lleva un salto de línea",
        "its path contains a line break",
    ),
    (
        "no se ha podido lanzar la copia",
        "the copy could not be started",
    ),
    (
        "en su carpeta no escribe solo root",
        "root is not the only one who can write to its folder",
    ),
    // --- Seguir ---
    ("▶ Seguir como root", "▶ Follow as root"),
    (
        "Vuelve a leer el fichero con sudo, que quizá pida la contraseña",
        "Reads the file with sudo again, which may ask for the password",
    ),
    (
        "Este fichero se seguía como root, y eso no se reabre solo. Pulsa «▶ Seguir como root» \
         cuando lo necesites.",
        "This file was being followed as root, and that does not reopen on its own. Press \
         “▶ Follow as root” when you need it.",
    ),
];
