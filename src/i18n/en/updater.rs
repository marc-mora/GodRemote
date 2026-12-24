//! (Véase `mod.rs`.) Descargar e instalar la versión nueva.

pub(super) const T: super::Table = &[
    // --- La barra de estado -----------------------------------------------------
    ("Descargando la {version}…", "Downloading {version}…"),
    (
        "Descargando la {version}… {percent}",
        "Downloading {version}… {percent}",
    ),
    (
        "⬆ Versión {version}, publicándose",
        "⬆ Version {version}, being published",
    ),
    ("⬆ Versión {version} lista", "⬆ Version {version} ready"),
    ("⬆ Instalando la {version}…", "⬆ Installing {version}…"),
    (
        "⬆ Versión {version} instalada",
        "⬆ Version {version} installed",
    ),
    (
        "Se instala al cerrar GodRemote. Pulsa para actualizar ahora o ver los cambios",
        "It is installed when you close GodRemote. Click to update now or see the changes",
    ),
    // --- La ventana ---------------------------------------------------------------
    ("Versión nueva", "New version"),
    ("GodRemote {version}", "GodRemote {version}"),
    ("Tienes la {version}.", "You have {version}."),
    (
        "Se descarga de GitHub y, antes de instalarla, se comprueba que la firma es la de GodRemote.",
        "It is downloaded from GitHub and, before it is installed, GodRemote checks that the signature is its own.",
    ),
    (
        "Se acaba de publicar y sus paquetes se están subiendo todavía. GodRemote mira cada poco si ya están.",
        "It has just been published and its packages are still being uploaded. GodRemote checks every so often whether they are there.",
    ),
    (
        "Se está descargando. Puedes seguir trabajando: GodRemote no se cierra solo.",
        "It is being downloaded. You can keep working: GodRemote does not close on its own.",
    ),
    (
        "La está descargando otra ventana de GodRemote.",
        "Another GodRemote window is downloading it.",
    ),
    (
        "El instalador está en marcha. Cierra GodRemote para que pueda seguir.",
        "The installer is running. Close GodRemote so that it can go on.",
    ),
    (
        "Ya está instalada: lo ha hecho otra ventana de GodRemote al cerrarse. Se usará la próxima vez que lo abras.",
        "It is already installed: another GodRemote window did it on closing. It will be used the next time you open GodRemote.",
    ),
    (
        "Ya está descargada y comprobada. Se instala al cerrar GodRemote.",
        "It is downloaded and checked. It is installed when you close GodRemote.",
    ),
    (
        "Ya está descargada y comprobada. Instalarla necesita permisos de administrador: abre un terminal con la orden escrita, léela y pulsa Intro. Cuando acabe, cierra GodRemote y vuelve a abrirlo.",
        "It is downloaded and checked. Installing it needs administrator permissions: open a terminal with the command typed in, read it and press Enter. When it finishes, close GodRemote and open it again.",
    ),
    (
        "Ya está descargada y comprobada. {why} Abre la imagen de disco, cierra GodRemote y arrástralo a Aplicaciones.",
        "It is downloaded and checked. {why} Open the disk image, close GodRemote and drag it to Applications.",
    ),
    (
        "Esta copia viene del paquete .deb: la versión nueva se descarga sola, pero instalarla necesita permisos de administrador. GodRemote te deja la orden escrita en un terminal.",
        "This copy comes from the .deb package: the new version is downloaded on its own, but installing it needs administrator permissions. GodRemote leaves the command typed in a terminal for you.",
    ),
    (
        "macOS está usando una copia temporal de GodRemote, que no se puede cambiar.",
        "macOS is using a temporary copy of GodRemote, which cannot be changed.",
    ),
    (
        "GodRemote se ha abierto desde una imagen de disco, donde no se puede cambiar.",
        "GodRemote was opened from a disk image, where it cannot be changed.",
    ),
    (
        "macOS no deja que GodRemote se cambie solo donde está.",
        "macOS does not let GodRemote change itself where it is.",
    ),
    (
        "Si la actualizas ahora, GodRemote se cierra y se vuelve a abrir con tus pestañas, menos las de conexiones sin guardar, contenedores, comparaciones y ficheros abiertos en el editor.",
        "If you update now, GodRemote closes and opens again with your tabs, except those of unsaved connections, containers, comparisons and files open in the editor.",
    ),
    (
        "Hay otra ventana de GodRemote abierta. La versión nueva se instala al cerrar la última.",
        "Another GodRemote window is open. The new version is installed when you close the last one.",
    ),
    ("Actualizar y volver a abrir", "Update and reopen"),
    ("Cerrar y volver a abrir", "Close and reopen"),
    ("Descargar y actualizar", "Download and update"),
    ("Volver a intentarlo", "Try again"),
    ("Abrir un terminal", "Open a terminal"),
    ("Abrir la imagen de disco", "Open the disk image"),
    ("Ver los cambios", "See the changes"),
    (
        "Abre la página de esa versión en el navegador",
        "Opens that version's page in the browser",
    ),
    ("Saltar esta versión", "Skip this version"),
    (
        "No se vuelve a hablar de ella hasta que haya otra. Se puede cambiar de idea en los ajustes",
        "It is not mentioned again until there is another one. You can change your mind in the settings",
    ),
    ("Actualizar GodRemote", "Update GodRemote"),
    ("No se pudo abrir: {error}", "Could not open it: {error}"),
    // --- Lo que no ha salido bien ---------------------------------------------------
    (
        "No se ha podido descargar: {reason}.",
        "It could not be downloaded: {reason}.",
    ),
    (
        "No se ha podido instalar: {reason}.",
        "It could not be installed: {reason}.",
    ),
    (
        "Se vuelve a intentar {when}.",
        "It will be tried again {when}.",
    ),
    (
        "GodRemote sigue como estaba, en la {version}.",
        "GodRemote stays as it was, on {version}.",
    ),
    (
        "esa versión no trae lo que hace falta para instalarse sola",
        "that version does not come with what it needs to install itself",
    ),
    (
        "la descarga lleva a un sitio que no es GitHub",
        "the download leads to a place that is not GitHub",
    ),
    (
        "la firma no es la de GodRemote, así que no se instala",
        "the signature is not GodRemote's, so it is not installed",
    ),
    (
        "esa versión hay que instalarla a mano esta vez",
        "that version has to be installed by hand this time",
    ),
    (
        "no se entiende el fichero que describe esa versión",
        "the file describing that version cannot be understood",
    ),
    (
        "lo publicado es de otra versión",
        "what is published belongs to another version",
    ),
    (
        "esa versión no trae el paquete de esta copia",
        "that version does not include the package for this copy",
    ),
    (
        "el paquete ha llegado incompleto o estropeado",
        "the package arrived incomplete or damaged",
    ),
    (
        "no se ha podido guardar en la carpeta de datos de GodRemote",
        "it could not be saved in GodRemote's data folder",
    ),
    (
        "no queda sitio en el disco",
        "there is no space left on the disk",
    ),
    (
        "no se ha podido abrir el paquete",
        "the package could not be opened",
    ),
    (
        "el programa nuevo no funciona en este equipo",
        "the new program does not work on this computer",
    ),
    (
        "el sistema no ha dejado cambiar el programa donde está",
        "the system did not let the program be changed where it is",
    ),
    (
        "no se ha podido abrir el instalador",
        "the installer could not be opened",
    ),
    ("el instalador no terminó", "the installer did not finish"),
    (
        "la versión nueva se cerraba nada más abrirse",
        "the new version closed as soon as it was opened",
    ),
    ("no se sabe por qué", "the reason is not known"),
    (
        "la conexión se cortó a medias",
        "the connection was cut halfway",
    ),
    ("una respuesta mal formada", "a malformed answer"),
    ("demasiadas redirecciones", "too many redirects"),
    (
        "{done} bytes en lugar de {size}",
        "{done} bytes instead of {size}",
    ),
    // --- La actividad -----------------------------------------------------------------
    ("Ver la versión nueva", "See the new version"),
    ("Dejar de descargarla", "Stop downloading it"),
    // --- Los ajustes --------------------------------------------------------------------
    (
        "Descargarla e instalarla sola",
        "Download and install it automatically",
    ),
    (
        "Descarga el paquete de esta copia, comprueba que lo ha firmado quien publica GodRemote y lo instala al cerrar la aplicación. GodRemote no se cierra ni se reinicia por su cuenta",
        "Downloads the package for this copy, checks that it was signed by whoever publishes GodRemote and installs it when you close the application. GodRemote never closes or restarts on its own",
    ),
    (
        "Solo con el aviso de arriba activado",
        "Only with the notice above turned on",
    ),
    (
        "Esta copia no se puede actualizar sola. {why}",
        "This copy cannot update itself. {why}",
    ),
    (
        "No se publican paquetes para este sistema.",
        "No packages are published for this system.",
    ),
    (
        "No lleva dentro la clave con la que se comprueban las versiones nuevas.",
        "It does not carry the key used to check new versions.",
    ),
    ("La has compilado tú.", "You compiled it yourself."),
    (
        "El ejecutable tiene otro nombre y no se sabe de qué paquete salió.",
        "The executable has another name, and there is no telling which package it came from.",
    ),
    (
        "No se puede escribir en la carpeta donde está.",
        "The folder it is in cannot be written to.",
    ),
    (
        "No se sabe dónde está el ejecutable.",
        "There is no telling where the executable is.",
    ),
    (
        "Pediste saltar la {version}.",
        "You asked to skip {version}.",
    ),
    ("Volver a ofrecerla", "Offer it again"),
];
