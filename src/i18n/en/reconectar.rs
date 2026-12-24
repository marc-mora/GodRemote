//! (Véase `mod.rs`.) No perder datos y no insistir donde no sirve: los ficheros
//! que no se entienden, y las conexiones que no van a salir.

pub(super) const T: super::Table = &[
    // --- Los ficheros de datos que no se entienden (`src/damaged.rs`) -------
    (
        "No se pudo leer {fichero} y se ha empezado sin él; antes de escribir encima se \
         apartará una copia ({error})",
        "{fichero} could not be read, so GodRemote started without it; a copy will be set aside \
         before writing over it ({error})",
    ),
    (
        "{fichero}: {n} elemento(s) no se entienden y se han dejado fuera; antes de escribir \
         encima se apartará una copia",
        "{fichero}: {n} item(s) are not understood and were left out; a copy will be set aside \
         before writing over it",
    ),
    (
        "{fichero} no se entendía: se ha apartado como {copia} antes de escribir encima",
        "{fichero} could not be understood: it was set aside as {copia} before writing over it",
    ),
    (
        "{fichero} no se pudo leer y no se ha podido apartar ({error}): no se ha escrito encima",
        "{fichero} could not be read and could not be set aside ({error}): it was not written over",
    ),
    (
        "⚠ No se ha podido leer sessions.json, el fichero de tus equipos.",
        "⚠ sessions.json, the file with your hosts, could not be read.",
    ),
    (
        "No se ha tocado. Puedes restaurar una copia de seguridad (en los ajustes, «Importar y \
         copias de seguridad»); si guardas algo antes, se aparta con otro nombre.",
        "It has not been touched. You can restore a backup (in the settings, “Import and \
         backups”); if you save anything before that, it is set aside under another name.",
    ),
    // --- Los ficheros que se siguen (`src/ui/follow_view.rs`) ---------------
    (
        "Vuelve a conectar y a leer el fichero desde su final, sin perder lo recibido",
        "Connects again and reads the file from its end, keeping what was received",
    ),
    // --- Lo que se conecta solo (`src/ui/refused.rs`) -----------------------
    (
        "la contraseña guardada no ha servido para entrar, y no se vuelve a mandar sola: \
         corrígela y pídelo a mano",
        "the saved password did not work, and it is not sent again on its own: correct it and \
         ask for it by hand",
    ),
    (
        "no se ha podido entrar con lo guardado: el servidor no ha aceptado la contraseña o el \
         código, o ha cortado al recibirlos. Se vuelve a probar más tarde, o cuando lo pidas a mano",
        "could not get in with what is saved: the server did not accept the password or the \
         code, or hung up on receiving them. It is tried again later, or when you ask for it by hand",
    ),
    // --- El saludo SSH (`src/ssh.rs`) ---------------------------------------
    (
        "El servidor acepta la conexión, pero no contesta al saludo SSH (se ha esperado \
         {secs} s). Puede estar saturado, o no haber un servidor SSH en ese puerto",
        "The server accepts the connection but does not answer the SSH greeting (waited \
         {secs} s). It may be overloaded, or there may be no SSH server on that port",
    ),
];
