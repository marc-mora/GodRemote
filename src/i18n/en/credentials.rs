//! (Véase `mod.rs`.) Credenciales guardadas del baúl, bloqueo al cerrar y keepalive.

pub(super) const T: super::Table = &[
    // --- Keepalive: ajustes y fichas --------------------------------------
    (
        "Mantener viva la conexión: cada",
        "Keep the connection alive: every",
    ),
    ("s; darla por perdida tras", "s; consider it lost after"),
    ("sin respuesta", "unanswered"),
    (
        "Tras ese rato sin recibir nada del servidor se le manda un keepalive; cualquier cosa \
         que llegue pone la cuenta a cero. Si no contesta a tantos seguidos, la conexión se da \
         por perdida y la reconexión automática la vuelve a abrir. 0 segundos: no se manda; 0 \
         sin respuesta: se manda pero nunca se da por perdida (para servidores que no \
         contestan a los keepalives). SSH (también SFTP, saltos, túneles y panel de estado) usa \
         el keepalive del protocolo; Telnet, VNC, RDP y FTP, el de TCP del sistema",
        "After that long without receiving anything from the server, a keepalive is sent; \
         anything that arrives resets the count. If that many in a row go unanswered, the \
         connection is considered lost and automatic reconnection opens it again. 0 seconds: \
         none is sent; 0 unanswered: they are sent but the connection is never considered lost \
         (for servers that do not answer keepalives). SSH (also SFTP, jump hosts, tunnels and \
         the status dashboard) uses the protocol's keepalive; Telnet, VNC, RDP and FTP, the \
         system's TCP one",
    ),
    ("sin keepalive", "no keepalive"),
    (
        "cada {secs} s, sin darla nunca por perdida",
        "every {secs} s, never considered lost",
    ),
    (
        "cada {secs} s; perdida tras {max} sin respuesta (unos {total} s)",
        "every {secs} s; lost after {max} unanswered (about {total} s)",
    ),
    (
        "Sin keepalive, un cortafuegos o un router puede olvidar una conexión que pasa un rato \
         sin tráfico, y una conexión caída no se nota hasta que se escribe algo.",
        "Without keepalive, a firewall or router may forget a connection that goes a while \
         without traffic, and a dropped connection is not noticed until something is typed.",
    ),
    ("Conexión: keepalive", "Connection: keepalive"),
    (
        "Keepalive propio para este equipo",
        "Own keepalive for this host",
    ),
    (
        "El de su carpeta «{folder}»: {what}",
        "Its folder's, \"{folder}\": {what}",
    ),
    ("El de ⚙ Ajustes: {what}", "The one in ⚙ Settings: {what}"),
    ("Keepalive para estos equipos", "Keepalive for these hosts"),
    (
        "Lo usan los equipos de la carpeta y de sus subcarpetas que no tengan el suyo; sin él, \
         el de ⚙ Ajustes",
        "Used by the hosts in the folder and its subfolders that do not have their own; \
         without it, the one in ⚙ Settings",
    ),
    ("keepalive", "keepalive"),
    // --- Al cerrarse la shell del servidor por inactividad ---------------
    (
        "La shell del servidor ha cerrado la sesión por llevar un rato sin teclear nada \
         (TMOUT o autologout del servidor). El keepalive mantiene viva la conexión, pero no \
         puede evitar esto; con tmux la sesión sigue en el servidor y se vuelve a ella al \
         reconectar",
        "The server's shell closed the session after a while with nothing typed (the \
         server's TMOUT or autologout). Keepalive keeps the connection alive, but cannot \
         prevent this; with tmux the session stays on the server and reconnecting goes back \
         to it",
    ),
    // --- Bloqueo del baúl -------------------------------------------------
    (
        "Bloquear el baúl solo al cerrar GodRemote",
        "Lock the vault only when GodRemote closes",
    ),
    (
        "El baúl sigue abierto mientras GodRemote esté abierto (y Bitwarden y las bases de \
         KeePass, que se bloquean con él). Se puede bloquear a mano en 🔐 Baúl ➡ Bloquear. \
         Quien use tu sesión de este equipo podrá conectar con las contraseñas guardadas",
        "The vault stays open while GodRemote is open (and so do Bitwarden and the KeePass \
         databases, which lock with it). It can be locked by hand in 🔐 Vault ➡ Lock. Anyone \
         who uses your session on this computer will be able to connect with the saved \
         passwords",
    ),
    // --- Sincronización ---------------------------------------------------
    ("credencial del baúl", "vault credential"),
    // --- Credenciales guardadas: en la ficha -------------------------------
    ("Credencial del baúl", "Vault credential"),
    (
        "Una credencial guardada en el baúl con nombre, que pueden usar varios equipos: \
         cambiarla la cambia en todos",
        "A named credential saved in the vault, which several hosts can use: changing it \
         changes it for all of them",
    ),
    ("{name} (usuario {user})", "{name} (user {user})"),
    (
        "Baúl bloqueado: desbloquéalo para ver o elegir la credencial.",
        "Vault locked: unlock it to see or choose the credential.",
    ),
    (
        "Se usará la credencial elegida; al conectar se pedirá desbloquear el baúl.",
        "The chosen credential will be used; when connecting you will be asked to unlock \
         the vault.",
    ),
    (
        "(credencial borrada: elige otra)",
        "(credential deleted: choose another)",
    ),
    ("(sin elegir)", "(not chosen)"),
    (
        "No hay credenciales: créalas en 🔐 Baúl ➡ Ver lo guardado…, o guarda aquí la de un \
         equipo",
        "There are no credentials: create them in 🔐 Vault ➡ View stored secrets…, or save a \
         host's one here",
    ),
    (
        "Al conectar se usa la contraseña de la credencial y, si aquí no hay usuario, el suyo. \
         Cambiarla en 🔐 Baúl ➡ Ver lo guardado… la cambia en todos los equipos que la usan.",
        "When connecting, the credential's password is used and, if there is no user here, \
         its user. Changing it in 🔐 Vault ➡ View stored secrets… changes it for every host \
         that uses it.",
    ),
    (
        "Al conectar se usa la contraseña de la credencial como passphrase de la clave. \
         Cambiarla en 🔐 Baúl ➡ Ver lo guardado… la cambia en todos los equipos que la usan.",
        "When connecting, the credential's password is used as the key's passphrase. \
         Changing it in 🔐 Vault ➡ View stored secrets… changes it for every host that uses \
         it.",
    ),
    (
        "Elige la credencial del baúl",
        "Choose the vault credential",
    ),
    (
        "Guardar como credencial del baúl…",
        "Save as a vault credential…",
    ),
    (
        "Crea en el baúl una credencial con nombre con esta contraseña, para elegirla en otros \
         equipos; este equipo pasa a usarla",
        "Creates a named credential in the vault with this password, to choose it on other \
         hosts; this host starts using it",
    ),
    (
        "Escribe la contraseña (o guárdala antes en el baúl)",
        "Type the password (or save it in the vault first)",
    ),
    ("Nombre de la credencial", "Credential name"),
    ("p. ej. root producción", "e.g. production root"),
    (
        "No hay contraseña que guardar",
        "There is no password to save",
    ),
    // --- Credenciales guardadas: en el visor del baúl ----------------------
    ("Credenciales guardadas ({n})", "Saved credentials ({n})"),
    (
        "Solo hay credenciales guardadas",
        "There are only saved credentials",
    ),
    ("➕ Nueva credencial…", "➕ New credential…"),
    (
        "Una contraseña con nombre (y, si quieres, su usuario) que eliges en la ficha de \
         varios equipos o carpetas: «Contraseña ➡ Credencial del baúl»",
        "A named password (and, if you like, its user) that you choose in the form of \
         several hosts or folders: \"Password ➡ Vault credential\"",
    ),
    (
        "Ninguna todavía. Sirven para usar la misma contraseña en varios equipos y cambiarla \
         en un solo sitio.",
        "None yet. They let several hosts use the same password and change it in a single \
         place.",
    ),
    (
        "Credencial creada en el baúl",
        "Credential created in the vault",
    ),
    ("usuario {user}", "user {user}"),
    ("sin usar", "unused"),
    ("1 equipo o carpeta", "1 host or folder"),
    ("{n} equipos o carpetas", "{n} hosts or folders"),
    (
        "Ver qué equipos y carpetas la usan",
        "See which hosts and folders use it",
    ),
    (
        "Renombrar, cambiar el usuario o la contraseña",
        "Rename, change the user or the password",
    ),
    (
        "Borrar la credencial del baúl",
        "Delete the credential from the vault",
    ),
    (
        "Ningún equipo ni carpeta la usa.",
        "No host or folder uses it.",
    ),
    ("📁 Carpeta «{path}»", "📁 Folder \"{path}\""),
    ("Credencial cambiada", "Credential changed"),
    (
        "Credencial cambiada: vale ya para quien la usa",
        "Credential changed: it now applies where it is used",
    ),
    (
        "Credencial cambiada: vale ya para sus {n} equipos o carpetas",
        "Credential changed: it now applies to its {n} hosts or folders",
    ),
    (
        "¿Borrar «{name}» del baúl?",
        "Delete \"{name}\" from the vault?",
    ),
    (
        "La usan: {names}. Si la borras, se quedan sin ella: pedirán la contraseña al conectar \
         hasta que les elijas otra.",
        "Used by: {names}. If you delete it, they are left without it: they will ask for the \
         password when connecting until you choose another one for them.",
    ),
    (
        "Credencial «{name}» borrada",
        "Credential \"{name}\" deleted",
    ),
    (
        "p. ej. Administrador del dominio",
        "e.g. Domain administrator",
    ),
    ("Nueva contraseña", "New password"),
    ("o passphrase de una clave", "or a key's passphrase"),
    ("vacía: no se cambia", "empty: not changed"),
    // --- Credenciales guardadas: al conectar y en el diagnóstico ----------
    (
        "Usuario para {host} (lo pone la credencial guardada del baúl, que no se puede leer)",
        "User for {host} (the saved vault credential provides it, but it cannot be read)",
    ),
    (
        "Para conectar con una credencial guardada, desbloquea el baúl.",
        "To connect with a saved credential, unlock the vault.",
    ),
    (
        "Contraseña: de la credencial «{name}» del baúl",
        "Password: from the vault credential \"{name}\"",
    ),
    (
        "Passphrase: de la credencial «{name}» del baúl",
        "Passphrase: from the vault credential \"{name}\"",
    ),
    (
        "Contraseña: de una credencial del baúl que no se puede leer (baúl bloqueado o \
         credencial borrada): se preguntará",
        "Password: from a vault credential that cannot be read (vault locked or credential \
         deleted): it will be asked for",
    ),
    (
        "Passphrase: de una credencial del baúl que no se puede leer (baúl bloqueado o \
         credencial borrada): se preguntará",
        "Passphrase: from a vault credential that cannot be read (vault locked or credential \
         deleted): it will be asked for",
    ),
    // --- Credenciales guardadas: errores ------------------------------------
    (
        "La credencial necesita un nombre",
        "The credential needs a name",
    ),
    (
        "Ya hay una credencial con ese nombre",
        "There is already a credential with that name",
    ),
    (
        "La contraseña de la credencial no puede estar vacía",
        "The credential's password cannot be empty",
    ),
    (
        "La credencial ya no está en el baúl",
        "The credential is no longer in the vault",
    ),
];
