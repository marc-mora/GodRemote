//! (Véase `mod.rs`.) Terminal: elevar a root, soltar ficheros y reabrir pestañas.

pub(super) const T: super::Table = &[
    // Soltar ficheros sobre la pestaña de un terminal.
    (
        "⬆ Suelta para subir: no se sabe en qué carpeta está el terminal y se preguntará",
        "⬆ Drop to upload: there is no telling which folder the terminal is in, so you will be \
         asked",
    ),
    ("⬆ Subiendo", "⬆ Uploading"),
    ("A {carpeta} de este equipo", "To {carpeta} on this host"),
    ("Cancelar esta subida", "Cancel this upload"),
    (
        "Subido {nombre} a {carpeta}",
        "{nombre} uploaded to {carpeta}",
    ),
    ("No se ha subido {nombre}", "{nombre} was not uploaded"),
    (
        "No se pudo subir {nombre}: {error}",
        "{nombre} could not be uploaded: {error}",
    ),
    (
        "No se pudo subir {path}: {error}",
        "{path} could not be uploaded: {error}",
    ),
    (
        "Se ha cortado la subida a este equipo: {error}",
        "The upload to this host was cut off: {error}",
    ),
    ("¿A qué carpeta se sube?", "Which folder should it go to?"),
    (
        "«{pestana}» no dice en qué carpeta está, así que no se puede adivinar. Se pueden subir \
         las {n} cosas soltadas a tu carpeta de inicio.",
        "\"{pestana}\" does not say which folder it is in, so there is no guessing it. The {n} \
         dropped items can be uploaded to your home folder.",
    ),
    ("Subir a la carpeta de inicio", "Upload to the home folder"),
    ("«{ruta}» ya existe", "\"{ruta}\" already exists"),
    (
        "En el servidor ocupa {destino} y lo que se sube, {origen}.",
        "On the server it takes {destino} and what is being uploaded, {origen}.",
    ),
    (
        "Hacer lo mismo con el resto de la subida",
        "Do the same with the rest of the upload",
    ),
    ("Continuar donde se quedó", "Continue where it left off"),
    // «⬆ Elevar a root» en el terminal.
    ("⬆ Elevar a root", "⬆ Become root"),
    (
        "Abre una shell de root en esta misma sesión con «sudo -i»: no se abre otra conexión. Si \
         sudo pide la contraseña, se pregunta y no se guarda.",
        "Opens a root shell in this same session with \"sudo -i\": no second connection is \
         opened. If sudo asks for the password, you are asked for it and it is not saved.",
    ),
    (
        "Hay una aplicación ocupando el terminal: sal de ella para elevar a root",
        "An application is using the terminal: leave it to become root",
    ),
    ("Elevando a root…", "Becoming root…"),
    ("⚠ root", "⚠ root"),
    (
        "Esta pestaña está en una shell de root: cuidado con lo que se hace.",
        "This tab is in a root shell: be careful with what you do.",
    ),
    ("Esta pestaña está como root", "This tab is now root"),
    ("⬇ Salir de root", "⬇ Leave root"),
    (
        "Escribe «exit» para volver a tu shell de antes",
        "Types \"exit\" to go back to your previous shell",
    ),
    (
        "sudo pide la contraseña para abrir una shell de root en esta pestaña. No se guarda: se \
         usa y se olvida.",
        "sudo asks for the password to open a root shell in this tab. It is not saved: it is \
         used and then forgotten.",
    ),
    (
        "sudo no ha abierto una shell de root",
        "sudo did not open a root shell",
    ),
    (
        "sudo no ha abierto una shell de root: {detalle}",
        "sudo did not open a root shell: {detalle}",
    ),
    (
        "No se ha podido saber si sudo ha abierto una shell de root: la pestaña sigue como estaba",
        "There was no way to tell whether sudo opened a root shell: the tab is left as it was",
    ),
    // Reabrir la última pestaña cerrada (Ctrl+Mayús+T).
    ("Reabrir la pestaña cerrada", "Reopen the closed tab"),
    ("reabrir la pestaña cerrada", "reopen the closed tab"),
    (
        "No hay ninguna pestaña cerrada que reabrir",
        "There is no closed tab to reopen",
    ),
    ("Pestaña «{nombre}» reabierta", "Tab \"{nombre}\" reopened"),
    // Conexión rápida: una orden `ssh` pegada entera.
    (
        "También vale una orden ssh pegada entera («ssh -p 2222 -i ~/.ssh/clave ana@equipo»): se \
         lee, nunca se ejecuta.",
        "A whole pasted ssh command also works (\"ssh -p 2222 -i ~/.ssh/key ana@host\"): it is \
         read, never run.",
    ),
    (
        "La orden no dice a qué equipo conectar",
        "The command does not say which host to connect to",
    ),
    (
        "Faltan comillas de cierre en la orden",
        "The command has an unclosed quote",
    ),
    (
        "Se ha pasado por alto lo que venía tras «{caracter}»: la orden solo se lee, nunca se \
         ejecuta",
        "Everything after \"{caracter}\" was skipped: the command is only read, never run",
    ),
    (
        "«{palabra}» no parece un equipo: se ha pasado por alto",
        "\"{palabra}\" does not look like a host: it was skipped",
    ),
    (
        "No se entiende la opción «{opcion}»: se ha pasado por alto",
        "The \"{opcion}\" option is not understood: it was skipped",
    ),
    (
        "No se entiende la opción «-{opcion}»: se ha pasado por alto",
        "The \"-{opcion}\" option is not understood: it was skipped",
    ),
    (
        "A «-{opcion}» le falta su valor: se ha pasado por alto",
        "\"-{opcion}\" has no value: it was skipped",
    ),
    (
        "No se entiende «-o {opcion}»: se ha pasado por alto",
        "\"-o {opcion}\" is not understood: it was skipped",
    ),
    (
        "No se usa la opción «{opcion}» de la orden: se ha pasado por alto",
        "The command's \"{opcion}\" option is not used: it was skipped",
    ),
    (
        "No se ejecuta ninguna orden en el equipo: se ha pasado por alto «{orden}»",
        "No command is run on the host: \"{orden}\" was skipped",
    ),
    (
        "«{puerto}» no es un puerto válido: se usa el de siempre",
        "\"{puerto}\" is not a valid port: the usual one is used",
    ),
    (
        "{opcion} aparece más de una vez: se usa «{valor}» y se pasa por alto «{otro}»",
        "{opcion} appears more than once: \"{valor}\" is used and \"{otro}\" is skipped",
    ),
    (
        "El usuario del equipo («{destino}») manda sobre el de la opción («{opcion}»)",
        "The user in the host (\"{destino}\") wins over the one in the option (\"{opcion}\")",
    ),
    (
        "De los saltos encadenados solo se usa el primero",
        "Of the chained jump hosts, only the first one is used",
    ),
    (
        "No se entiende el salto «{salto}»: se ha pasado por alto",
        "The \"{salto}\" jump host is not understood: it was skipped",
    ),
    (
        "No hay ningún equipo SSH del árbol que sea «{salto}»: se conecta sin salto (añádelo como \
         salto en la ficha del equipo)",
        "No SSH host in the tree is \"{salto}\": connecting with no jump host (add it as a jump \
         host in the host's details)",
    ),
];
