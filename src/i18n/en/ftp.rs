//! (Véase `mod.rs`.) FTP y FTPS en el explorador de ficheros.

pub(super) const T: super::Table = &[
    // --- Ficha del equipo (model.rs, ui/ftp_ui.rs) --------------------------
    (
        "FTPS explícito (AUTH TLS) — recomendado",
        "Explicit FTPS (AUTH TLS) — recommended",
    ),
    ("FTPS implícito (puerto 990)", "Implicit FTPS (port 990)"),
    (
        "Sin cifrar (la contraseña viaja en claro)",
        "Unencrypted (the password travels in clear text)",
    ),
    (
        "Indica el usuario o marca «Anónimo»",
        "Enter the user or tick \"Anonymous\"",
    ),
    ("Anónimo", "Anonymous"),
    (
        "Entrar como «anonymous», sin contraseña (servidores de descargas públicas)",
        "Log in as \"anonymous\", without a password (public download servers)",
    ),
    ("Cifrado", "Encryption"),
    (
        "Conecta al puerto de siempre y pide TLS antes de enviar nada. El certificado se \
         comprueba; si no es de una autoridad conocida, se pregunta la primera vez.",
        "Connects to the usual port and asks for TLS before sending anything. The certificate \
         is checked; if it is not from a known authority, you are asked the first time.",
    ),
    (
        "TLS desde el primer momento, normalmente en el puerto 990 (servidores antiguos).",
        "TLS from the very start, usually on port 990 (older servers).",
    ),
    (
        "Sin cifrar: la contraseña y los ficheros viajan en claro. Se avisará antes de enviar \
         la contraseña.",
        "Unencrypted: the password and the files travel in clear text. You will be warned \
         before the password is sent.",
    ),
    (
        "No avisar antes de enviar la contraseña sin cifrar",
        "Don't warn before sending the password unencrypted",
    ),
    (
        "Esta edición («SSH reforzada») no tiene FTP: el equipo se guarda tal cual, pero para \
         conectar hace falta la edición completa.",
        "This edition (hardened SSH) has no FTP: the host is kept as it is, but connecting \
         needs the full edition.",
    ),
    (
        "Esta edición («SSH reforzada») no tiene FTP: abre este equipo con la edición completa \
         de GodRemote",
        "This edition (hardened SSH) has no FTP: open this host with the full edition of \
         GodRemote",
    ),
    // --- Aviso de sin cifrar (ui/sftp_view/ftp.rs) ---------------------------
    ("FTP sin cifrar", "Unencrypted FTP"),
    (
        "La conexión con {host} no está cifrada: la contraseña y los ficheros viajarán en claro \
         y cualquiera en la red puede leerlos o cambiarlos.",
        "The connection to {host} is not encrypted: the password and the files will travel in \
         clear text and anyone on the network can read or change them.",
    ),
    (
        "Si el servidor admite FTPS, cambia «Cifrado» en la ficha del equipo a «FTPS explícito \
         (AUTH TLS)».",
        "If the server supports FTPS, change \"Encryption\" in the host's settings to \
         \"Explicit FTPS (AUTH TLS)\".",
    ),
    (
        "No volver a avisar para este equipo",
        "Don't warn again for this host",
    ),
    ("Conectar sin cifrar", "Connect unencrypted"),
    (
        "Cancelado: la contraseña no se ha enviado sin cifrar",
        "Cancelled: the password has not been sent unencrypted",
    ),
    // --- Explorador (ui/sftp_view.rs y sftp.rs) -------------------------------
    ("Conexión FTP cerrada.", "FTP connection closed."),
    (
        "El servidor no deja cambiar permisos (SITE CHMOD)",
        "The server does not allow changing permissions (SITE CHMOD)",
    ),
    (
        "No disponible en FTP: hace falta ejecutar sha256sum en el servidor, y eso solo se \
         puede por SSH",
        "Not available over FTP: it needs to run sha256sum on the server, and that is only \
         possible over SSH",
    ),
    (
        "Esta conexión no lo admite (no es SFTP)",
        "This connection does not support it (it is not SFTP)",
    ),
    // --- Conexión (ftp.rs, ftp/conn.rs) ---------------------------------------
    (
        "Conectando a {host}:{port} por FTP (sin cifrar)…",
        "Connecting to {host}:{port} over FTP (unencrypted)…",
    ),
    (
        "Conectando a {host}:{port} por FTPS…",
        "Connecting to {host}:{port} over FTPS…",
    ),
    ("Negociando TLS…", "Negotiating TLS…"),
    (
        "Contraseña FTP de {user}@{host}",
        "FTP password for {user}@{host}",
    ),
    (
        "El servidor no la ha aceptado ({reason}). Contraseña FTP de {user}@{host}",
        "The server did not accept it ({reason}). FTP password for {user}@{host}",
    ),
    (
        "No se ha podido entrar en {host} como {user}: {reason}",
        "Could not log in to {host} as {user}: {reason}",
    ),
    (
        "El servidor no admite la entrada anónima: {reply}",
        "The server does not allow anonymous login: {reply}",
    ),
    (
        "El servidor pide una cuenta (ACCT), y GodRemote no la admite",
        "The server asks for an account (ACCT), which GodRemote does not support",
    ),
    (
        "La contraseña no puede llevar saltos de línea",
        "The password cannot contain line breaks",
    ),
    (
        "El servidor no admite FTPS explícito (AUTH TLS); prueba con «FTPS implícito» o, si de \
         verdad no tiene TLS, «Sin cifrar»",
        "The server does not support explicit FTPS (AUTH TLS); try \"Implicit FTPS\" or, if it \
         really has no TLS, \"Unencrypted\"",
    ),
    (
        "El servidor no deja cifrar los canales de datos (PROT P)",
        "The server does not allow encrypting the data channels (PROT P)",
    ),
    (
        "La conexión ya estaba cifrada",
        "The connection was already encrypted",
    ),
    (
        "Se ha perdido la conexión con el servidor FTP",
        "The connection to the FTP server was lost",
    ),
    (
        "Tiempo de espera agotado con el servidor FTP",
        "Timed out waiting for the FTP server",
    ),
    (
        "Nombre no válido para FTP (lleva saltos de línea): {name}",
        "Name not valid for FTP (it contains line breaks): {name}",
    ),
    ("Respuesta de PWD no válida", "Invalid reply to PWD"),
    ("Respuesta de PASV no válida", "Invalid reply to PASV"),
    ("Respuesta de MLST no válida", "Invalid reply to MLST"),
    (
        "No se pudo abrir el canal de datos",
        "Could not open the data channel",
    ),
    (
        "No se pudo cifrar el canal de datos",
        "Could not encrypt the data channel",
    ),
    (
        "No se pudo cerrar el canal de datos",
        "Could not close the data channel",
    ),
    (
        "El canal de datos se ha quedado parado",
        "The data channel has stalled",
    ),
    (
        "El canal de datos presenta otro certificado que el de control: se corta",
        "The data channel presents a different certificate from the control channel: \
         disconnecting",
    ),
    (
        "El servidor exige que el canal de datos reanude la sesión TLS del de control y no lo \
         ha aceptado (en vsftpd, la opción «require_ssl_reuse»)",
        "The server requires the data channel to resume the TLS session of the control \
         channel and did not accept it (in vsftpd, the \"require_ssl_reuse\" option)",
    ),
    ("Se ha cortado el listado", "The listing was cut off"),
    (
        "El listado de la carpeta es demasiado grande",
        "The folder listing is too large",
    ),
    (
        "El servidor no deja reanudar la descarga (REST)",
        "The server does not allow resuming the download (REST)",
    ),
    ("No existe: {path}", "Does not exist: {path}"),
    // --- Respuestas (ftp/reply.rs) ----------------------------------------------
    (
        "Respuesta FTP no válida: {line}",
        "Invalid FTP reply: {line}",
    ),
    ("Respuesta FTP demasiado larga", "FTP reply too long"),
    (
        "El servidor cerró la conexión a media respuesta",
        "The server closed the connection in the middle of a reply",
    ),
    (
        "Línea demasiado larga en la respuesta del servidor FTP",
        "Line too long in the FTP server's reply",
    ),
    (
        "El servidor FTP cerró la conexión",
        "The FTP server closed the connection",
    ),
    // --- Certificado (ftp/tls.rs) ------------------------------------------------
    (
        "Nombre de equipo no válido para TLS",
        "Host name not valid for TLS",
    ),
    (
        "No lo firma ninguna autoridad conocida (¿autofirmado o de una autoridad propia?).",
        "It is not signed by any known authority (self-signed, or from a private authority?).",
    ),
    (
        "Es de otro nombre: no corresponde a este equipo.",
        "It is for another name: it does not match this host.",
    ),
    ("Ha caducado.", "It has expired."),
    ("Aún no es válido.", "It is not valid yet."),
    ("Está revocado.", "It has been revoked."),
    ("No es válido: {error}", "It is not valid: {error}"),
    ("No se ha podido comprobar.", "It could not be checked."),
    // --- Con KeePass o Bitwarden (ftp.rs) -------------------------------------
    (
        "Falta el usuario: no lo indican ni el equipo ni la entrada",
        "The user is missing: neither the host nor the entry gives one",
    ),
    // --- Textos generales que enumeran los protocolos (ui/mod.rs, ui/settings_view.rs)
    (
        "Gestor de conexiones remotas · SSH · SFTP · FTP · RDP · VNC · Telnet · Serie",
        "Remote connection manager · SSH · SFTP · FTP · RDP · VNC · Telnet · Serial",
    ),
    (
        "Por él pasa la primera conexión hacia cada equipo (SSH, SFTP, FTP, Telnet, VNC y RDP \
         integrado; también el primer salto y los túneles del gestor). Las direcciones de este \
         mismo equipo nunca pasan por el proxy, y cada equipo puede pedir conexión directa en su \
         ficha.",
        "The first connection to each host goes through it (SSH, SFTP, FTP, Telnet, VNC and \
         built-in RDP; also the first jump host and the tunnels of the tunnel manager). \
         Addresses of this very computer never go through the proxy, and each host can ask for \
         a direct connection in its own settings.",
    ),
];
