//! (Véase `mod.rs`.) Credenciales de Bitwarden (herramienta `bw`) y ruta del agente SSH.

pub(super) const T: super::Table = &[
    // --- Bitwarden: la referencia y los errores (bitwarden.rs) ---
    (
        "Elige la entrada de Bitwarden de la que sale la contraseña",
        "Choose the Bitwarden entry the password comes from",
    ),
    (
        "no se encuentra la herramienta de Bitwarden «{program}» (instálala, por ejemplo con «npm \
         install -g @bitwarden/cli», o indica su ruta en Ajustes)",
        "the Bitwarden tool \"{program}\" cannot be found (install it, for example with \"npm \
         install -g @bitwarden/cli\", or enter its path in Settings)",
    ),
    (
        "no hay ninguna sesión iniciada en Bitwarden: ejecuta una vez «bw login» en un terminal \
         (con un servidor propio, antes «bw config server https://…»)",
        "nobody is logged in to Bitwarden: run \"bw login\" once in a terminal (with your own \
         server, \"bw config server https://…\" first)",
    ),
    (
        "el baúl de Bitwarden está bloqueado",
        "the Bitwarden vault is locked",
    ),
    (
        "la contraseña maestra de Bitwarden no es correcta",
        "the Bitwarden master password is wrong",
    ),
    (
        "no se ha dado la contraseña maestra de Bitwarden",
        "the Bitwarden master password was not given",
    ),
    (
        "la entrada ya no está en Bitwarden",
        "the entry is no longer in Bitwarden",
    ),
    (
        "la entrada está en la papelera de Bitwarden",
        "the entry is in the Bitwarden trash",
    ),
    (
        "la entrada de Bitwarden no es de inicio de sesión",
        "the Bitwarden entry is not a login",
    ),
    (
        "la herramienta de Bitwarden no ha contestado a tiempo",
        "the Bitwarden tool did not answer in time",
    ),
    (
        "la herramienta de Bitwarden ha devuelto demasiados datos (afina la búsqueda)",
        "the Bitwarden tool returned too much data (narrow the search)",
    ),
    (
        "la herramienta de Bitwarden ha devuelto algo que no se entiende",
        "the Bitwarden tool returned something that cannot be understood",
    ),
    ("bw dice: {detail}", "bw says: {detail}"),
    (
        "ha terminado con un error, sin decir cuál",
        "it ended with an error without saying which",
    ),
    // --- Bitwarden: al conectar ---
    (
        "Contraseña maestra de Bitwarden",
        "Bitwarden master password",
    ),
    (
        "Contraseña maestra de Bitwarden ({cuenta})",
        "Bitwarden master password ({cuenta})",
    ),
    (
        "Esa no es. Contraseña maestra de Bitwarden",
        "That is not it. Bitwarden master password",
    ),
    (
        "Esa no es. Contraseña maestra de Bitwarden ({cuenta})",
        "That is not it. Bitwarden master password ({cuenta})",
    ),
    ("Desbloqueando Bitwarden…", "Unlocking Bitwarden…"),
    ("Sincronizando Bitwarden…", "Syncing Bitwarden…"),
    (
        "No se ha podido sincronizar Bitwarden ({reason}): se usa lo que ya tenía bw",
        "Bitwarden could not be synced ({reason}): what bw already had is used",
    ),
    (
        "Leyendo la entrada de Bitwarden…",
        "Reading the Bitwarden entry…",
    ),
    (
        "La entrada «{name}» de Bitwarden pide la contraseña maestra cada vez que se usa.",
        "The Bitwarden entry \"{name}\" asks for the master password every time it is used.",
    ),
    (
        "La clave TOTP de la entrada de Bitwarden no se entiende: se pedirá el código",
        "The TOTP key of the Bitwarden entry cannot be understood: the code will be asked for",
    ),
    (
        "Credenciales leídas de Bitwarden («{entry}»)",
        "Credentials read from Bitwarden (\"{entry}\")",
    ),
    (
        "No se ha podido usar Bitwarden: {reason}.",
        "Bitwarden could not be used: {reason}.",
    ),
    (
        "Usuario para {host} (no lo indican ni el equipo ni Bitwarden)",
        "User for {host} (neither the host nor Bitwarden gives one)",
    ),
    // --- Bitwarden: el campo de las fichas (ui/bitwarden_view.rs) ---
    ("De Bitwarden", "From Bitwarden"),
    (
        "Se lee, al conectar, de una entrada de Bitwarden (o de un servidor propio, como \
         Vaultwarden) con su herramienta oficial «bw». GodRemote solo la lee: nunca modifica el \
         baúl de Bitwarden",
        "It is read, when connecting, from a Bitwarden entry (or from your own server, such as \
         Vaultwarden) with its official \"bw\" tool. GodRemote only reads it: it never changes \
         the Bitwarden vault",
    ),
    (
        "Buscar la entrada en Bitwarden",
        "Search for the entry in Bitwarden",
    ),
    (
        "Entrada {id} de Bitwarden. Se localiza por este identificador: puedes renombrarla o \
         moverla de carpeta en Bitwarden",
        "Bitwarden entry {id}. It is found by this identifier: you can rename it or move it to \
         another folder in Bitwarden",
    ),
    (
        "Bitwarden desbloqueado en esta sesión",
        "Bitwarden unlocked in this session",
    ),
    (
        "Cuando el servidor pida un código de verificación se contesta con el de la entrada de \
         Bitwarden (lo calcula GodRemote con su clave TOTP), salvo que el equipo tenga su propio \
         secreto en «Segundo factor»",
        "When the server asks for a verification code it is answered with the one from the \
         Bitwarden entry (GodRemote computes it from its TOTP key), unless the host has its own \
         secret under \"Second factor\"",
    ),
    (
        "Al conectar se lee la entrada con «bw» (si Bitwarden está bloqueado se pide su \
         contraseña maestra, que no se guarda) y se usa su contraseña; también su usuario, si \
         aquí no hay.",
        "When connecting, the entry is read with \"bw\" (if Bitwarden is locked its master \
         password is asked for, and it is not saved) and its password is used; its user too, if \
         there is none here.",
    ),
    (
        "Al conectar se lee la entrada con «bw» (si Bitwarden está bloqueado se pide su \
         contraseña maestra, que no se guarda) y se usa su contraseña como passphrase de la \
         clave.",
        "When connecting, the entry is read with \"bw\" (if Bitwarden is locked its master \
         password is asked for, and it is not saved) and its password is used as the passphrase \
         of the key.",
    ),
    // --- Bitwarden: el selector de entradas ---
    ("Credenciales de Bitwarden", "Bitwarden credentials"),
    ("Consultando Bitwarden…", "Asking Bitwarden…"),
    (
        "No hay ninguna sesión iniciada en Bitwarden.",
        "Nobody is logged in to Bitwarden.",
    ),
    (
        "GodRemote no inicia la sesión (puede pedir la verificación en dos pasos): hazlo una vez \
         en un terminal con «bw login». Con un servidor propio (Vaultwarden, por ejemplo), antes: \
         «bw config server https://tu-servidor».",
        "GodRemote does not log in (it may ask for two-step verification): do it once in a \
         terminal with \"bw login\". With your own server (Vaultwarden, for example), first: \
         \"bw config server https://your-server\".",
    ),
    (
        "Servidor configurado: {server}",
        "Configured server: {server}",
    ),
    (
        "Abrir un terminal con «bw login»",
        "Open a terminal with \"bw login\"",
    ),
    (
        "Se abre en una pestaña de terminal local. Cuando termines, vuelve aquí y pulsa \
         «Reintentar»",
        "It opens in a local terminal tab. When you are done, come back here and press \"Retry\"",
    ),
    (
        "La contraseña maestra no es correcta.",
        "The master password is wrong.",
    ),
    (
        "Bitwarden se ha bloqueado: vuelve a desbloquearlo.",
        "Bitwarden has been locked: unlock it again.",
    ),
    (
        "No se guarda en ningún sitio. GodRemote vuelve a bloquear Bitwarden cuando se bloquea su \
         baúl y al cerrarse.",
        "It is not saved anywhere. GodRemote locks Bitwarden again when its vault is locked and \
         when it closes.",
    ),
    (
        "No se ha podido sincronizar ({reason}): se ve lo que ya tenía bw.",
        "It could not be synced ({reason}): you see what bw already had.",
    ),
    (
        "🔍 Buscar por nombre, usuario o dirección",
        "🔍 Search by name, user or address",
    ),
    (
        "Traer lo último del servidor de Bitwarden (bw sync)",
        "Fetch the latest from the Bitwarden server (bw sync)",
    ),
    ("Buscando…", "Searching…"),
    ("Sincronizado con el servidor.", "Synced with the server."),
    (
        "No se ha podido sincronizar: {reason}.",
        "It could not be synced: {reason}.",
    ),
    (
        "No hay entradas de inicio de sesión.",
        "There are no login entries.",
    ),
    (
        " · hay más: afina la búsqueda",
        " · there are more: narrow the search",
    ),
    // --- Bitwarden: los ajustes ---
    ("Herramienta bw", "bw tool"),
    ("la que haya en el PATH", "the one in the PATH"),
    (
        "Ruta del programa «bw», la herramienta oficial de línea de órdenes de Bitwarden (o su \
         nombre, si está en el PATH). Es de este equipo: no se sincroniza",
        "Path of the \"bw\" program, the official Bitwarden command line tool (or its name, if \
         it is in the PATH). It belongs to this computer: it is not synced",
    ),
    ("Elegir el programa bw", "Choose the bw program"),
    ("Herramienta de Bitwarden (bw)", "Bitwarden tool (bw)"),
    (
        "Ver la versión de bw, su servidor y si hay sesión iniciada",
        "Show the bw version, its server and whether someone is logged in",
    ),
    ("servidor de Bitwarden", "Bitwarden server"),
    ("sin sesión iniciada", "not logged in"),
    ("{cuenta}, bloqueado", "{cuenta}, locked"),
    (
        "{cuenta}, desbloqueado por GodRemote",
        "{cuenta}, unlocked by GodRemote",
    ),
    ("{cuenta}, desbloqueado", "{cuenta}, unlocked"),
    (
        "bw {version} · {server} · {state}",
        "bw {version} · {server} · {state}",
    ),
    ("Bloquear Bitwarden", "Lock Bitwarden"),
    (
        "Para sacar las contraseñas de Bitwarden (o de Vaultwarden) instala su herramienta «bw» \
         (npm install -g @bitwarden/cli) e inicia sesión una vez en un terminal con «bw login» \
         (con un servidor propio, antes «bw config server https://…»). Después, en la ficha de \
         cada equipo: Contraseña ➡ De Bitwarden. La contraseña maestra se pide al conectar y no \
         se guarda; Bitwarden se vuelve a bloquear cuando se bloquea el baúl de GodRemote y al \
         cerrar.",
        "To take passwords from Bitwarden (or Vaultwarden), install its \"bw\" tool (npm install \
         -g @bitwarden/cli) and log in once in a terminal with \"bw login\" (with your own \
         server, \"bw config server https://…\" first). Then, in each host's form: Password ➡ \
         From Bitwarden. The master password is asked for when connecting and is not saved; \
         Bitwarden is locked again when the GodRemote vault is locked and on closing.",
    ),
    // --- Bitwarden: la aplicación ---
    (
        "Bitwarden bloqueado (se ha bloqueado el baúl de GodRemote)",
        "Bitwarden locked (the GodRemote vault was locked)",
    ),
    (
        "Bitwarden bloqueado por inactividad",
        "Bitwarden locked after inactivity",
    ),
    // --- La ruta del agente SSH (agent.rs y ui/auth_extras.rs) ---
    (
        "no se pudo conectar con el agente SSH de {path} (la ruta de los ajustes)",
        "could not connect to the SSH agent at {path} (the path in the settings)",
    ),
    ("Ruta del agente SSH", "SSH agent path"),
    ("la tubería de OpenSSH", "the OpenSSH pipe"),
    ("la de SSH_AUTH_SOCK", "the one in SSH_AUTH_SOCK"),
    (
        "Para usar el agente SSH de un gestor de contraseñas en lugar del habitual: el socket (en \
         Windows, la tubería) donde escucha. Vale para los equipos con «Agente SSH» y para \
         «Reenviar el agente SSH». Por ejemplo, Bitwarden: ~/.bitwarden-ssh-agent.sock; \
         1Password: ~/.1password/agent.sock (en macOS, ~/Library/Group \
         Containers/2BUA8C4S2C.com.1password/t/agent.sock). KeePassXC carga sus claves en el \
         agente del sistema: con él no hace falta cambiar nada. ~ es tu carpeta personal. Es de \
         este equipo: no se sincroniza",
        "To use the SSH agent of a password manager instead of the usual one: the socket (on \
         Windows, the pipe) it listens on. It applies to hosts with \"SSH agent\" and to \
         \"Forward the SSH agent\". For example, Bitwarden: ~/.bitwarden-ssh-agent.sock; \
         1Password: ~/.1password/agent.sock (on macOS, ~/Library/Group \
         Containers/2BUA8C4S2C.com.1password/t/agent.sock). KeePassXC loads its keys into the \
         system agent: with it nothing needs to change. ~ is your home folder. It belongs to \
         this computer: it is not synced",
    ),
    ("El habitual (vacío)", "The usual one (empty)"),
    (
        "La tubería del servicio ssh-agent de OpenSSH",
        "The pipe of the OpenSSH ssh-agent service",
    ),
    (
        "El de la variable SSH_AUTH_SOCK (también el de KeePassXC)",
        "The one in the SSH_AUTH_SOCK variable (KeePassXC's too)",
    ),
    (
        "No hay nada en esa ruta: ¿está abierto el gestor de contraseñas y su agente SSH \
         activado?",
        "There is nothing at that path: is the password manager open with its SSH agent enabled?",
    ),
];
