//! Credenciales de KeePass y desbloqueo del baúl con el sistema. (Véase
//! `mod.rs`.)

pub(super) const T: super::Table = &[
    // --- Desbloqueo: opción, botón y casilla de cada sistema ----------------
    (
        "Desbloquear el baúl con el llavero del escritorio",
        "Unlock the vault with the desktop keyring",
    ),
    ("🔓 Con el llavero", "🔓 With the keyring"),
    (
        "Guardarla en el llavero del escritorio para no escribirla más",
        "Save it in the desktop keyring so you don't have to type it again",
    ),
    (
        "Desbloquear el baúl con Windows Hello (huella, cara o PIN)",
        "Unlock the vault with Windows Hello (fingerprint, face or PIN)",
    ),
    ("🔓 Con Windows Hello", "🔓 With Windows Hello"),
    (
        "Usar Windows Hello (huella, cara o PIN) la próxima vez",
        "Use Windows Hello (fingerprint, face or PIN) next time",
    ),
    (
        "Desbloquear el baúl con Touch ID",
        "Unlock the vault with Touch ID",
    ),
    ("🔓 Con Touch ID", "🔓 With Touch ID"),
    ("Usar Touch ID la próxima vez", "Use Touch ID next time"),
    ("Recordarla en este equipo", "Remember it on this computer"),
    (
        "la ventana de GodRemote no está lista para Windows Hello; pulsa el botón para \
         reintentarlo",
        "the GodRemote window is not ready for Windows Hello; press the button to try again",
    ),
    // --- KeePass: la referencia y los errores (keepass.rs) ---
    (
        "Indica el fichero de la base de KeePass (.kdbx)",
        "Enter the KeePass database file (.kdbx)",
    ),
    (
        "Elige la entrada de KeePass de la que sale la contraseña",
        "Choose the KeePass entry the password comes from",
    ),
    ("(sin título)", "(untitled)"),
    (
        "no se puede leer la base de KeePass ({detail})",
        "the KeePass database cannot be read ({detail})",
    ),
    (
        "la contraseña maestra de KeePass guardada ya no vale",
        "the saved KeePass master password is no longer valid",
    ),
    (
        "hace falta la contraseña maestra de KeePass",
        "the KeePass master password is needed",
    ),
    (
        "la contraseña maestra de KeePass (o su fichero de clave) no es correcta",
        "the KeePass master password (or its key file) is wrong",
    ),
    (
        "no se puede leer el fichero de clave de KeePass ({detail})",
        "the KeePass key file cannot be read ({detail})",
    ),
    (
        "la base de KeePass no es válida: {detail}",
        "the KeePass database is not valid: {detail}",
    ),
    (
        "{path}: ocupa más de {max} MiB",
        "{path}: it is larger than {max} MiB",
    ),
    (
        "pide un coste desmedido para derivar su clave ({what}); no se abre",
        "it asks for an excessive key derivation cost ({what}); it will not be opened",
    ),
    ("su cabecera está incompleta", "its header is incomplete"),
    (
        "su cabecera tiene un valor mal formado",
        "its header has a malformed value",
    ),
    ("{rounds} rondas de AES", "{rounds} AES rounds"),
    ("{mib} MiB de memoria", "{mib} MiB of memory"),
    ("{lanes} hilos", "{lanes} threads"),
    (
        "{iterations} pasadas sobre {mib} MiB",
        "{iterations} passes over {mib} MiB",
    ),
    (
        "no es una base de KeePass en formato KDBX 3 o 4",
        "it is not a KeePass database in KDBX 3 or 4 format",
    ),
    (
        "está dañada o incompleta ({detail})",
        "it is damaged or incomplete ({detail})",
    ),
    (
        "la librería de KeePass no ha podido leerla",
        "the KeePass library could not read it",
    ),
    // --- KeePass: al conectar ---
    (
        "Abriendo la base de KeePass «{name}»…",
        "Opening the KeePass database \"{name}\"…",
    ),
    (
        "Contraseña maestra de la base de KeePass «{name}»",
        "Master password of the KeePass database \"{name}\"",
    ),
    (
        "La contraseña maestra que había guardada ya no vale. Contraseña maestra de la base de \
         KeePass «{name}»",
        "The saved master password is no longer valid. Master password of the KeePass database \
         \"{name}\"",
    ),
    (
        "Esa no es. Contraseña maestra de la base de KeePass «{name}»",
        "That is not it. Master password of the KeePass database \"{name}\"",
    ),
    (
        "no se ha dado la contraseña maestra de KeePass",
        "the KeePass master password was not given",
    ),
    (
        "la entrada «{label}» ya no está en la base de KeePass «{name}»",
        "the entry \"{label}\" is no longer in the KeePass database \"{name}\"",
    ),
    (
        "la entrada «{label}» está en la papelera de la base de KeePass «{name}»",
        "the entry \"{label}\" is in the recycle bin of the KeePass database \"{name}\"",
    ),
    (
        "Credenciales leídas de KeePass («{entry}»)",
        "Credentials read from KeePass (\"{entry}\")",
    ),
    (
        "No se ha podido usar KeePass: {reason}.",
        "KeePass could not be used: {reason}.",
    ),
    (
        "Usuario para {host} (no lo indican ni el equipo ni KeePass)",
        "User for {host} (neither the host nor KeePass gives one)",
    ),
    ("Usuario", "User"),
    // --- KeePass: el campo de las fichas (ui/keepass_view.rs) ---
    ("Baúl o preguntar", "Vault or ask"),
    (
        "La contraseña se guarda en el baúl de GodRemote o, si no se guarda, se pregunta al \
         conectar",
        "The password is saved in the GodRemote vault or, if it is not saved, asked for when \
         connecting",
    ),
    (
        "La passphrase se guarda en el baúl de GodRemote o, si no se guarda, se pregunta al \
         conectar",
        "The passphrase is saved in the GodRemote vault or, if it is not saved, asked for when \
         connecting",
    ),
    ("De KeePass", "From KeePass"),
    (
        "Se lee, al conectar, de una entrada de una base de KeePass (.kdbx). GodRemote solo lee \
         la base: nunca la modifica",
        "It is read, when connecting, from an entry of a KeePass database (.kdbx). GodRemote \
         only reads the database: it never changes it",
    ),
    (
        "base de KeePass: ~/claves.kdbx",
        "KeePass database: ~/passwords.kdbx",
    ),
    (
        "Ruta del fichero .kdbx en este equipo. Si sincronizas la configuración, viaja como \
         texto: en cada equipo tiene que estar en el mismo sitio",
        "Path of the .kdbx file on this computer. If you sync the configuration it travels as \
         text: it has to be in the same place on every computer",
    ),
    ("Elegir la base de KeePass", "Choose the KeePass database"),
    ("Base de KeePass (.kdbx)", "KeePass database (.kdbx)"),
    (
        "fichero de clave (si la base lo usa)",
        "key file (if the database uses one)",
    ),
    (
        "Elegir el fichero de clave de KeePass",
        "Choose the KeePass key file",
    ),
    ("Fichero de clave de KeePass", "KeePass key file"),
    ("(entrada sin elegir)", "(no entry chosen)"),
    (
        "Entrada {uuid}. Se localiza por este identificador: puedes renombrarla o moverla de \
         grupo en KeePass",
        "Entry {uuid}. It is found by this identifier: you can rename it or move it to another \
         group in KeePass",
    ),
    ("Elegir entrada…", "Choose entry…"),
    (
        "Indica primero el fichero de la base",
        "Enter the database file first",
    ),
    (
        "Si la entrada trae TOTP, usarlo como segundo factor",
        "If the entry has a TOTP, use it as the second factor",
    ),
    (
        "Cuando el servidor pida un código de verificación se contesta con el de la entrada de \
         KeePass, salvo que el equipo tenga su propio secreto en «Segundo factor»",
        "When the server asks for a verification code it is answered with the one from the \
         KeePass entry, unless the host has its own secret under \"Second factor\"",
    ),
    (
        "Al conectar se abre la base (su contraseña maestra se pide la primera vez) y se usa la \
         contraseña de la entrada; también su usuario, si aquí no hay.",
        "When connecting, the database is opened (its master password is asked for the first \
         time) and the entry's password is used; its user too, if there is none here.",
    ),
    (
        "Al conectar se abre la base (su contraseña maestra se pide la primera vez) y se usa la \
         contraseña de la entrada como passphrase de la clave.",
        "When connecting, the database is opened (its master password is asked for the first \
         time) and the entry's password is used as the passphrase of the key.",
    ),
    (
        "Base abierta en esta sesión",
        "Database open in this session",
    ),
    (
        "Ese fichero no está en este equipo: al conectar se pedirá a mano.",
        "That file is not on this computer: you will be asked when connecting.",
    ),
    // --- KeePass: el selector de entradas ---
    ("Entradas de «{base}»", "Entries of \"{base}\""),
    (
        "Abriendo la base de KeePass…",
        "Opening the KeePass database…",
    ),
    ("Reintentar", "Retry"),
    (
        "Contraseña maestra de la base de KeePass",
        "Master password of the KeePass database",
    ),
    (
        "La contraseña maestra que había guardada ya no vale.",
        "The saved master password is no longer valid.",
    ),
    (
        "La contraseña maestra (o el fichero de clave) no es correcta.",
        "The master password (or the key file) is wrong.",
    ),
    (
        "No se ha podido abrir la base.",
        "The database could not be opened.",
    ),
    (
        "Guardarla en el baúl de GodRemote",
        "Save it in the GodRemote vault",
    ),
    (
        "Con el baúl de GodRemote abierto no se volverá a preguntar. Sin marcarla se recuerda \
         solo mientras GodRemote siga abierto y el baúl no se bloquee",
        "With the GodRemote vault open you will not be asked again. If unchecked it is only \
         remembered while GodRemote stays open and the vault is not locked",
    ),
    (
        "Se recordará mientras GodRemote siga abierto (con el baúl bloqueado no se puede \
         guardar).",
        "It will be remembered while GodRemote stays open (it cannot be saved with the vault \
         locked).",
    ),
    ("Abrir", "Open"),
    (
        "🔍 Buscar por título, grupo o usuario",
        "🔍 Search by title, group or user",
    ),
    ("La base no tiene entradas.", "The database has no entries."),
    ("Ninguna entrada coincide.", "No entry matches."),
    (
        "Se muestran {shown} de {total} entradas: afina la búsqueda",
        "Showing {shown} of {total} entries: narrow the search",
    ),
    ("{n} entrada(s)", "{n} entry(ies)"),
    (
        " · la base es enorme: no se ha leído entera",
        " · the database is huge: it was not read in full",
    ),
    ("   (sin contraseña)", "   (no password)"),
    // --- KeePass: la aplicación ---
    (
        "Contraseñas maestras de KeePass olvidadas por inactividad",
        "KeePass master passwords forgotten after inactivity",
    ),
    (
        "Contraseña maestra de KeePass guardada en el baúl",
        "KeePass master password saved in the vault",
    ),
    (
        "No se pudo guardar en el baúl: {error}",
        "Could not save to the vault: {error}",
    ),
    ("Contraseña maestra de KeePass", "KeePass master password"),
    (
        "Bases de KeePass (o ficheros de clave) que no están en este equipo (se avisará al \
         conectar): {lista}",
        "KeePass databases (or key files) that are not on this computer (you will be warned \
         when connecting): {lista}",
    ),
    // --- Desbloquear el baúl con el sistema (os_unlock.rs y su vista) ---
    ("el llavero del escritorio", "the desktop keyring"),
    (
        "Ganas no tener que escribir la contraseña maestra en este equipo. A cambio, queda \
         guardada en el llavero de tu sesión (GNOME Keyring, KWallet…): quien pueda usar tu \
         sesión de este equipo podrá abrir el baúl. Aquí no hay huella: lo protege la sesión.",
        "You no longer have to type the master password on this computer. In exchange, it is \
         stored in your session's keyring (GNOME Keyring, KWallet…): anyone who can use your \
         session on this computer will be able to open the vault. There is no fingerprint \
         here: your session protects it.",
    ),
    (
        "Leyendo la contraseña maestra del llavero del escritorio…",
        "Reading the master password from the desktop keyring…",
    ),
    ("Windows Hello", "Windows Hello"),
    (
        "Ganas abrir el baúl con Windows Hello (huella, cara o PIN) sin escribir la contraseña \
         maestra. A cambio, queda guardada en este equipo cifrada con tu cuenta de Windows \
         (DPAPI): Hello es solo una puerta de GodRemote, y un programa que se ejecute con tu \
         cuenta podría leerla sin pasar por él. Quien pueda usar tu sesión de este equipo podrá \
         abrir el baúl.",
        "You can open the vault with Windows Hello (fingerprint, face or PIN) without typing \
         the master password. In exchange, it is stored on this computer encrypted with your \
         Windows account (DPAPI): Hello is only a gate in GodRemote, and a program running \
         under your account could read it without going through Hello. Anyone who can use your \
         session on this computer will be able to open the vault.",
    ),
    (
        "Confirma con Windows Hello que eres tú…",
        "Confirm with Windows Hello that it is you…",
    ),
    (
        "Touch ID o la contraseña del Mac",
        "Touch ID or the Mac password",
    ),
    (
        "Ganas abrir el baúl con Touch ID o la contraseña del Mac sin escribir la contraseña \
         maestra. A cambio, queda guardada en tu llavero; Touch ID es solo una puerta de \
         GodRemote. Quien pueda usar tu sesión de este equipo podrá abrir el baúl. Como \
         GodRemote no está firmado con identidad de desarrollador, el llavero puede volver a \
         pedir permiso tras cada actualización. Experimental: en macOS no se ha visto \
         funcionar todavía.",
        "You can open the vault with Touch ID or the Mac password without typing the master \
         password. In exchange, it is stored in your keychain; Touch ID is only a gate in \
         GodRemote. Anyone who can use your session on this computer will be able to open the \
         vault. Since GodRemote is not signed with a developer identity, the keychain may ask \
         for permission again after each update. Experimental: it has not been seen working on \
         macOS yet.",
    ),
    (
        "Confirma con Touch ID o con la contraseña del Mac que eres tú…",
        "Confirm with Touch ID or the Mac password that it is you…",
    ),
    ("el almacén del sistema", "the system store"),
    (
        "Este sistema no tiene un almacén seguro que GodRemote sepa usar.",
        "This system has no secure store that GodRemote knows how to use.",
    ),
    ("Esperando al sistema…", "Waiting for the system…"),
    (
        "este sistema no tiene un almacén seguro que GodRemote sepa usar",
        "this system has no secure store that GodRemote knows how to use",
    ),
    (
        "abrir el baúl de credenciales de GodRemote",
        "open the GodRemote credential vault",
    ),
    ("escribe la contraseña maestra", "type the master password"),
    (
        "el almacén del sistema no devuelve lo que se ha guardado",
        "the system store does not return what was saved",
    ),
    (
        "se ha cancelado la verificación",
        "the verification was cancelled",
    ),
    (
        "En este equipo no hay ninguna contraseña maestra guardada.",
        "No master password is stored on this computer.",
    ),
    (
        "Desbloqueo con este equipo desactivado: ya no había nada guardado",
        "Unlocking with this computer turned off: nothing was stored any more",
    ),
    (
        "La contraseña guardada en este equipo ya no abre el baúl (¿la cambiaste en otro \
         equipo?). Escríbela: se actualizará lo guardado.",
        "The password stored on this computer no longer opens the vault (did you change it on \
         another computer?). Type it: what is stored will be updated.",
    ),
    (
        "Cancelado: escribe la contraseña maestra.",
        "Cancelled: type the master password.",
    ),
    (
        "No se ha podido usar {store}: {e}. Escribe la contraseña maestra.",
        "Could not use {store}: {e}. Type the master password.",
    ),
    (
        "No se ha activado el desbloqueo con este equipo: {e}",
        "Unlocking with this computer was not turned on: {e}",
    ),
    (
        "Contraseña maestra olvidada en este equipo",
        "Master password forgotten on this computer",
    ),
    (
        "No se ha podido borrar la contraseña maestra guardada en este equipo: {e}",
        "Could not delete the master password stored on this computer: {e}",
    ),
    (
        "Actualizada la contraseña maestra guardada en este equipo",
        "Updated the master password stored on this computer",
    ),
    (
        "No se ha podido actualizar la contraseña maestra guardada en este equipo ({e}): el \
         desbloqueo con este equipo queda desactivado",
        "Could not update the master password stored on this computer ({e}): unlocking with \
         this computer is now turned off",
    ),
    // --- Linux: secret-tool ---
    (
        "no está instalado secret-tool (paquete libsecret-tools)",
        "secret-tool is not installed (libsecret-tools package)",
    ),
    (
        "no se puede ejecutar secret-tool: {e}",
        "secret-tool cannot be run: {e}",
    ),
    (
        "el llavero del escritorio no ha contestado a tiempo",
        "the desktop keyring did not answer in time",
    ),
    (
        "el llavero del escritorio no contesta",
        "the desktop keyring does not answer",
    ),
    (
        "no hay llavero del escritorio ({detail})",
        "there is no desktop keyring ({detail})",
    ),
    (
        "GodRemote: contraseña maestra del baúl {path}",
        "GodRemote: master password of the vault {path}",
    ),
    (
        "el llavero del escritorio no la ha guardado ({detail})",
        "the desktop keyring did not save it ({detail})",
    ),
    (
        "lo guardado en el llavero no es texto",
        "what is stored in the keyring is not text",
    ),
    // --- Windows ---
    ("error de Windows: {e}", "Windows error: {e}"),
    (
        "este equipo no tiene lector de huella, cámara ni PIN de Windows Hello",
        "this computer has no fingerprint reader, camera or PIN for Windows Hello",
    ),
    (
        "Windows Hello no está configurado en tu cuenta",
        "Windows Hello is not set up for your account",
    ),
    (
        "una directiva del equipo desactiva Windows Hello",
        "a policy on this computer turns Windows Hello off",
    ),
    (
        "Windows Hello está ocupado; inténtalo de nuevo",
        "Windows Hello is busy; try again",
    ),
    (
        "Windows Hello no está disponible",
        "Windows Hello is not available",
    ),
    (
        "Windows Hello no te ha reconocido tras varios intentos",
        "Windows Hello did not recognise you after several attempts",
    ),
    (
        "Windows Hello no ha podido verificarte",
        "Windows Hello could not verify you",
    ),
    (
        "DPAPI no ha podido cifrarla: {e}",
        "DPAPI could not encrypt it: {e}",
    ),
    (
        "DPAPI no ha podido descifrarla (¿otra cuenta de Windows?): {e}",
        "DPAPI could not decrypt it (another Windows account?): {e}",
    ),
    ("lo guardado no es texto", "what is stored is not text"),
    // --- macOS ---
    (
        "macOS no puede verificarte: {e}",
        "macOS cannot verify you: {e}",
    ),
    (
        "macOS no ha podido verificar que eres tú",
        "macOS could not verify that it is you",
    ),
    (
        "el llavero no la ha guardado: {e}",
        "the keychain did not save it: {e}",
    ),
    (
        "el llavero no la devuelve: {e}",
        "the keychain does not return it: {e}",
    ),
    (
        "el llavero no la ha borrado: {e}",
        "the keychain did not delete it: {e}",
    ),
    // --- La vista (os_unlock_view.rs) ---
    ("experimental", "experimental"),
    (
        "Solo se ha compilado para este sistema: no se ha visto funcionar todavía. Si falla, se \
         pide la contraseña maestra como siempre",
        "It has only been built for this system: it has not been seen working yet. If it \
         fails, the master password is asked for as usual",
    ),
    (
        "Desbloquear el baúl con este equipo",
        "Unlock the vault with this computer",
    ),
    (
        "No disponible en este equipo: {reason}",
        "Not available on this computer: {reason}",
    ),
    (
        "No disponible en este equipo: {reason}.",
        "Not available on this computer: {reason}.",
    ),
    (
        "Desbloquea el baúl para activarlo",
        "Unlock the vault to turn it on",
    ),
    (
        "Es un ajuste de este equipo: no se sincroniza.",
        "This is a setting of this computer: it is not synced.",
    ),
    ("Activar", "Turn on"),
    (
        "Se comprueba que abre el baúl y se guarda en el almacén del sistema.",
        "It is checked that it opens the vault, and it is saved in the system store.",
    ),
    ("Olvidar en este equipo", "Forget on this computer"),
    ("🔓 Con este equipo", "🔓 With this computer"),
    (
        "Baúl desbloqueado con este equipo",
        "Vault unlocked with this computer",
    ),
    (
        "Desbloqueo con este equipo activado",
        "Unlocking with this computer turned on",
    ),
];
