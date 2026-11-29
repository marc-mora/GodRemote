//! (Véase `mod.rs`.) Abrir GodRemote desde fuera: línea de órdenes, enlaces
//! ssh://… y una sola ventana.

pub(super) const T: super::Table = &[
    // --- Análisis de la línea de órdenes y de los enlaces ---------------------
    (
        "El enlace traía una contraseña: se ha ignorado.",
        "The link carried a password: it has been ignored.",
    ),
    (
        "Se han ignorado los parámetros que traía el enlace.",
        "The parameters in the link have been ignored.",
    ),
    (
        "Se ha ignorado la ruta que traía el enlace.",
        "The path in the link has been ignored.",
    ),
    (
        "El enlace lleva una codificación «%» no válida",
        "The link has an invalid “%” encoding",
    ),
    (
        "Falta el equipo al que conectar",
        "The host to connect to is missing",
    ),
    (
        "El nombre del equipo es demasiado largo",
        "The host name is too long",
    ),
    (
        "«{equipo}» no es un nombre de equipo válido",
        "“{equipo}” is not a valid host name",
    ),
    (
        "«{equipo}» no es un nombre de equipo válido: solo puede llevar letras sin acentos, \
         números, «-», «.» y «_» (un nombre con acentos, en su forma xn--…)",
        "“{equipo}” is not a valid host name: it can only contain unaccented letters, digits, \
         “-”, “.” and “_” (a name with accents, in its xn--… form)",
    ),
    ("El usuario es demasiado largo", "The user name is too long"),
    (
        "«{usuario}» no es un usuario válido",
        "“{usuario}” is not a valid user",
    ),
    ("Puerto no válido", "Invalid port"),
    ("Dirección IPv6 mal formada", "Malformed IPv6 address"),
    (
        "Una dirección IPv6 va entre corchetes: [2001:db8::1]:22",
        "An IPv6 address goes in square brackets: [2001:db8::1]:22",
    ),
    ("El enlace es demasiado largo", "The link is too long"),
    (
        "El enlace lleva espacios o caracteres no válidos (deben ir codificados con «%»)",
        "The link contains spaces or invalid characters (they must be encoded with “%”)",
    ),
    (
        "No se entiende el enlace «{enlace}»",
        "Cannot understand the link “{enlace}”",
    ),
    (
        "GodRemote no abre los enlaces «{esquema}:» (sí ssh, sftp, rdp, vnc y telnet)",
        "GodRemote does not open “{esquema}:” links (only ssh, sftp, rdp, vnc and telnet)",
    ),
    (
        "El enlace lleva más de una «@»: no se sabe cuál es el equipo",
        "The link has more than one “@”: the host cannot be told apart",
    ),
    (
        "La ruta del enlace no es válida",
        "The path in the link is not valid",
    ),
    (
        "El enlace rdp:// no dice a qué equipo conectar",
        "The rdp:// link does not say which host to connect to",
    ),
    (
        "«{destino}» no es un destino válido",
        "“{destino}” is not a valid target",
    ),
    (
        "«{nombre}» no es un nombre de equipo válido",
        "“{nombre}” is not a valid host name",
    ),
    ("Demasiados argumentos", "Too many arguments"),
    (
        "Detrás de {marca} solo puede ir un enlace",
        "Only one link can follow {marca}",
    ),
    (
        "Falta el nombre del equipo detrás de {opcion}",
        "The host name is missing after {opcion}",
    ),
    ("Opción desconocida: {opcion}", "Unknown option: {opcion}"),
    (
        "Falta el destino detrás de «{protocolo}»: {protocolo} usuario@equipo[:puerto]",
        "The target is missing after “{protocolo}”: {protocolo} user@host[:port]",
    ),
    (
        "No se entiende «{argumento}»: escribe un enlace (ssh://usuario@equipo) o un protocolo y \
         un destino (ssh usuario@equipo)",
        "Cannot understand “{argumento}”: write a link (ssh://user@host) or a protocol and a \
         target (ssh user@host)",
    ),
    (
        "Como mucho se abren {max} pestañas de una vez",
        "At most {max} tabs can be opened at once",
    ),
    (
        "Argumento no válido: {argumento}",
        "Invalid argument: {argumento}",
    ),
    (
        "No hay ningún equipo guardado que se llame «{nombre}»",
        "There is no saved host called “{nombre}”",
    ),
    (
        "Hay {n} equipos guardados que se llaman «{nombre}»: escribe su ruta \
         (Carpeta/Sub/Nombre) o su identificador",
        "There are {n} saved hosts called “{nombre}”: write its path (Folder/Sub/Name) or its \
         identifier",
    ),
    ("No se abre nada: {error}", "Nothing is opened: {error}"),
    // --- Ayuda y versión ------------------------------------------------------
    ("Edición completa", "Full edition"),
    ("Edición SSH reforzada", "Hardened SSH edition"),
    (
        "{edition} · librería SSH russh {version}",
        "{edition} · SSH library russh {version}",
    ),
    (
        "Uso:\n  {programa} [DESTINO…]\n\nCada destino abre una pestaña:\n  \
         ssh://usuario@equipo:puerto    un enlace; también sftp://, rdp://, vnc:// y telnet://\n  \
         ssh usuario@equipo[:puerto]    lo mismo, con sftp, rdp, vnc o telnet\n  \
         --abrir \"Nombre\"               un equipo guardado, por su nombre, su ruta\n                                 \
         (Carpeta/Sub/Nombre) o su identificador (también --open)\n\nOpciones:\n  \
         -h, --help, --ayuda            esta ayuda\n  \
         -V, --version                  la versión\n  \
         --enlace URL                   lo usa el sistema para pasar un enlace\n",
        "Usage:\n  {programa} [TARGET…]\n\nEach target opens a tab:\n  \
         ssh://user@host:port           a link; also sftp://, rdp://, vnc:// and telnet://\n  \
         ssh user@host[:port]           the same, with sftp, rdp, vnc or telnet\n  \
         --open \"Name\"                  a saved host, by its name, its path\n                                 \
         (Folder/Sub/Name) or its identifier (also --abrir)\n\nOptions:\n  \
         -h, --help, --ayuda            this help\n  \
         -V, --version                  the version\n  \
         --enlace URL                   used by the system to pass a link\n",
    ),
    (
        "Los enlaces se confirman antes de conectar, y la contraseña que traigan se ignora.",
        "Links are confirmed before connecting, and any password they carry is ignored.",
    ),
    (
        "Si GodRemote ya está abierto, las pestañas se abren en esa ventana.",
        "If GodRemote is already open, the tabs open in that window.",
    ),
    // --- Registro en el sistema -----------------------------------------------
    (
        "GodRemote abre ahora los enlaces ssh://, sftp://, rdp://, vnc:// y telnet://.",
        "GodRemote now opens ssh://, sftp://, rdp://, vnc:// and telnet:// links.",
    ),
    (
        "Ahora no los abre GodRemote.",
        "GodRemote does not open them now.",
    ),
    (
        "GodRemote abre ahora los enlaces {suyos}; los demás ({otros}) los abre otro programa, o \
         ninguno.",
        "GodRemote now opens {suyos} links; the rest ({otros}) are opened by another program, or \
         by none.",
    ),
    (
        "Listo: GodRemote abrirá los enlaces ssh://, sftp://, rdp://, vnc:// y telnet://.",
        "Done: GodRemote will open ssh://, sftp://, rdp://, vnc:// and telnet:// links.",
    ),
    (
        "GodRemote ya no abre los enlaces ssh://, sftp://, rdp://, vnc:// ni telnet://.",
        "GodRemote no longer opens ssh://, sftp://, rdp://, vnc:// or telnet:// links.",
    ),
    (
        "No se sabe dónde está GodRemote: {error}",
        "Cannot tell where GodRemote is: {error}",
    ),
    (
        "No se encuentra {programa} (paquete xdg-utils): sin él no se pueden registrar los \
         enlaces",
        "{programa} was not found (xdg-utils package): links cannot be registered without it",
    ),
    (
        "No se pudo ejecutar {programa}: {error}",
        "Could not run {programa}: {error}",
    ),
    (
        "{programa} ha fallado: {error}",
        "{programa} failed: {error}",
    ),
    (
        "La ruta de GodRemote tiene caracteres que no caben en un .desktop",
        "The GodRemote path has characters that do not fit in a .desktop file",
    ),
    (
        "No se pudo escribir {ruta}: {error}",
        "Could not write {ruta}: {error}",
    ),
    (
        "La ruta de GodRemote no se puede escribir en el registro",
        "The GodRemote path cannot be written to the registry",
    ),
    (
        "No se pudo escribir en el registro ({clave}): error {codigo}",
        "Could not write to the registry ({clave}): error {codigo}",
    ),
    (
        "No se pudo borrar del registro ({clave}): error {codigo}",
        "Could not delete from the registry ({clave}): error {codigo}",
    ),
    (
        "Windows tiene elegido otro programa para {esquemas}: cámbialo en Configuración \
         (Aplicaciones, Aplicaciones predeterminadas).",
        "Windows has another program chosen for {esquemas}: change it in Settings (Apps, Default \
         apps).",
    ),
    (
        "En este sistema GodRemote no puede recibir los enlaces: usa la línea de órdenes.",
        "On this system GodRemote cannot receive links: use the command line.",
    ),
    // --- Confirmación --------------------------------------------------------
    (
        "Se ha pedido abrir un enlace: ¿conectar?",
        "Request to open a link: connect?",
    ),
    (
        "Otro programa (el navegador, por ejemplo) ha pedido abrir esta dirección:",
        "Another program (the browser, for example) has asked to open this address:",
    ),
    ("¿Con qué usuario?", "Which user?"),
    ("Protocolo", "Protocol"),
    ("Equipo", "Host"),
    ("Puerto", "Port"),
    ("Usuario", "User"),
    ("usuario", "user"),
    ("ninguno", "none"),
    ("Carpeta", "Folder"),
    (
        "Es el equipo guardado «{equipo}»: se usará su ficha (usuario, autenticación y saltos).",
        "It is the saved host “{equipo}”: its settings will be used (user, authentication and \
         jump hosts).",
    ),
    (
        "No coincide con ningún equipo guardado: será una conexión rápida, sin nada guardado.",
        "It does not match any saved host: it will be a quick connection, with nothing saved.",
    ),
    ("Después queda otra petición.", "One more request follows."),
    (
        "Después quedan {n} peticiones más.",
        "{n} more requests follow.",
    ),
    ("Conectar", "Connect"),
    ("Cancelar", "Cancel"),
    // --- Ajustes ---------------------------------------------------------------
    (
        "Enlaces ssh://, sftp://… y línea de órdenes",
        "ssh://, sftp://… links and command line",
    ),
    (
        "Abrir los enlaces en la ventana que ya esté abierta",
        "Open links in the window that is already open",
    ),
    (
        "Si GodRemote ya está abierto, los enlaces y los destinos de la línea de órdenes \
         (godremote ssh://…) abren una pestaña en esa ventana en lugar de otra nueva. Vale para \
         las próximas veces que se abra GodRemote",
        "If GodRemote is already open, links and command line targets (godremote ssh://…) open \
         a tab in that window instead of a new one. It applies the next times GodRemote is \
         opened",
    ),
    (
        "Usar GodRemote para los enlaces ssh://, sftp://…",
        "Use GodRemote for ssh://, sftp://… links",
    ),
    (
        "Solo para tu usuario y sin permisos de administrador: el sistema abrirá con GodRemote \
         los enlaces ssh://, sftp://, rdp://, vnc:// y telnet://",
        "Only for your user and without administrator rights: the system will open ssh://, \
         sftp://, rdp://, vnc:// and telnet:// links with GodRemote",
    ),
    ("Dejar de usarlo", "Stop using it"),
    (
        "Quita lo que registró GodRemote; lo de otros programas no se toca",
        "Removes what GodRemote registered; other programs' entries are left alone",
    ),
    (
        "En macOS los enlaces no llegan a GodRemote (la librería de ventanas no los entrega); la \
         línea de órdenes sí funciona: godremote ssh://usuario@equipo.",
        "On macOS links do not reach GodRemote (the windowing library does not deliver them); \
         the command line does work: godremote ssh://user@host.",
    ),
    (
        "Antes de conectar por un enlace se pide confirmación, y la contraseña que traiga se \
         ignora.",
        "Connecting through a link asks for confirmation first, and any password it carries is \
         ignored.",
    ),
    // --- Sincronización (nombre del ajuste) ------------------------------------
    ("una sola ventana", "single window"),
];
