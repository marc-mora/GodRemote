//! Contenedores: Docker, Podman y Kubernetes de un equipo, con su ventana,
//! sus pestañas y la opción de sudo. (Véase `mod.rs`.)

pub(super) const T: super::Table = &[
    // --- src/containers.rs ---
    ("Arrancar", "Start"),
    ("Parar", "Stop"),
    ("Reiniciar", "Restart"),
    ("en pausa", "paused"),
    ("reiniciándose", "restarting"),
    ("creado", "created"),
    ("parado", "stopped"),
    ("muerto", "dead"),
    ("eliminándose", "being removed"),
    (
        "kubectl contestó algo que no se entiende",
        "kubectl answered something that cannot be understood",
    ),
    (
        "La orden lleva caracteres no admitidos",
        "The command contains characters that are not allowed",
    ),
    ("no contestó en {secs} s", "did not answer within {secs} s"),
    (
        "El servidor no dejó abrir otro canal",
        "The server did not allow opening another channel",
    ),
    ("No se pudo lanzar la orden", "Could not start the command"),
    (
        "el servidor no aceptó ejecutar la orden",
        "the server refused to run the command",
    ),
    ("No se pudo ejecutar {program}", "Could not run {program}"),
    (
        "sudo pide contraseña en este equipo y GodRemote no la teclea: permite «sudo -n» \
         sin contraseña para docker/podman (NOPASSWD) o añade el usuario a su grupo \
         ({detalle})",
        "sudo asks for a password on this host and GodRemote does not type it: allow \
         \"sudo -n\" without a password for docker/podman (NOPASSWD) or add the user to their \
         group ({detalle})",
    ),
    (
        "sudo no lo permite: {detalle}",
        "sudo does not allow it: {detalle}",
    ),
    (
        "sudo no está instalado en este equipo",
        "sudo is not installed on this host",
    ),
    (
        "Sin permiso para hablar con Docker (¿el usuario no está en el grupo docker?): \
         prueba con «Usar sudo para docker/podman» ({detalle})",
        "No permission to talk to Docker (is the user not in the docker group?): try \"Use \
         sudo for docker/podman\" ({detalle})",
    ),
    (
        "El servicio de Docker no contesta (¿está en marcha?): {detalle}",
        "The Docker service does not answer (is it running?): {detalle}",
    ),
    ("terminó con código {code}", "exited with code {code}"),
    ("terminó sin dar su código", "exited without an exit code"),
    ("Espacio de nombres no válido", "Invalid namespace"),
    (
        "La lista de pods es demasiado grande: elige un espacio de nombres",
        "The pod list is too large: choose a namespace",
    ),
    (
        "Identificador de contenedor no válido",
        "Invalid container ID",
    ),
    (
        "Se perdió la conexión con el servidor",
        "The connection to the server was lost",
    ),
    (
        "La orden terminó con código {code}",
        "The command exited with code {code}",
    ),
    // --- src/ui/containers_view.rs ---
    ("este equipo", "this computer"),
    ("«{nombre}» arrancado", "\"{nombre}\" started"),
    ("«{nombre}» parado", "\"{nombre}\" stopped"),
    ("«{nombre}» reiniciado", "\"{nombre}\" restarted"),
    ("«{nombre}»: {error}", "\"{nombre}\": {error}"),
    ("🐳 Contenedores · {equipo}", "🐳 Containers · {equipo}"),
    ("⟳ Actualizar", "⟳ Refresh"),
    ("Ver también los parados", "Show stopped ones too"),
    ("Usar sudo para docker/podman", "Use sudo for docker/podman"),
    (
        "Para equipos donde el usuario no está en el grupo docker. Se usa «sudo -n»: si sudo \
         pide contraseña, se dice y no se espera. Se guarda en la ficha del equipo",
        "For hosts where the user is not in the docker group. \"sudo -n\" is used: if sudo \
         asks for a password, you are told so and nothing waits for it. It is saved in the \
         host's settings",
    ),
    ("filtrar…", "filter…"),
    ("Preguntando al equipo…", "Asking the host…"),
    ("Actualizado a las {hora}", "Updated at {hora}"),
    (
        "No se ha encontrado Docker, Podman ni kubectl en {equipo}.",
        "No Docker, Podman or kubectl found on {equipo}.",
    ),
    (
        "Se buscan en el PATH de una sesión SSH sin terminal y en /usr/local/bin, /snap/bin y \
         /opt/homebrew/bin.",
        "They are looked for in the PATH of an SSH session without a terminal and in \
         /usr/local/bin, /snap/bin and /opt/homebrew/bin.",
    ),
    (
        "{contenedor} @ {equipo} (registro)",
        "{contenedor} @ {equipo} (log)",
    ),
    (
        "¿Arrancar el contenedor «{nombre}» ({motor})?",
        "Start the container \"{nombre}\" ({motor})?",
    ),
    (
        "¿Parar el contenedor «{nombre}» ({motor})?",
        "Stop the container \"{nombre}\" ({motor})?",
    ),
    (
        "¿Reiniciar el contenedor «{nombre}» ({motor})?",
        "Restart the container \"{nombre}\" ({motor})?",
    ),
    ("en {equipo}", "on {equipo}"),
    ("Cancelar", "Cancel"),
    (
        "Abrir una shell (bash si lo tiene, si no sh)",
        "Open a shell (bash if it has it, otherwise sh)",
    ),
    ("No está en marcha", "It is not running"),
    (
        "Sin acciones: el servidor dio un nombre o un identificador no válido",
        "No actions: the server gave an invalid name or ID",
    ),
    (
        "Ver el registro: las últimas {n} líneas y lo que vaya llegando",
        "View the log: the last {n} lines and whatever comes next",
    ),
    ("No hay contenedores.", "No containers."),
    (
        "Se enseñan los {n} primeros.",
        "Only the first {n} are shown.",
    ),
    ("Nombre", "Name"),
    ("Imagen", "Image"),
    ("Estado", "Status"),
    ("Puertos", "Ports"),
    ("Antigüedad", "Age"),
    ("(sin acciones)", "(no actions)"),
    ("ID: {id}", "ID: {id}"),
    ("Kubernetes ({n} pods)", "Kubernetes ({n} pods)"),
    ("Contexto:", "Context:"),
    ("(ninguno)", "(none)"),
    ("Espacio de nombres:", "Namespace:"),
    ("{nombre} (el del contexto)", "{nombre} (the context's)"),
    ("(todos)", "(all)"),
    (
        "No se pudieron listar los espacios de nombres: {error}",
        "Could not list the namespaces: {error}",
    ),
    ("No hay pods.", "No pods."),
    (
        "Ninguno coincide con el filtro.",
        "Nothing matches the filter.",
    ),
    (
        "Abierta la pestaña «{titulo}»",
        "Opened the tab \"{titulo}\"",
    ),
    ("Espacio de nombres", "Namespace"),
    ("Listos", "Ready"),
    ("Reinicios", "Restarts"),
    (
        "Abre un terminal SSH o local",
        "Open an SSH or local terminal",
    ),
    // --- Enganches: árbol, terminal local, «🛠 Herramientas», ficha ---
    ("🐳 Contenedores…", "🐳 Containers…"),
    (
        "Docker, Podman y Kubernetes de este equipo: shell, registro, arrancar y parar",
        "Docker, Podman and Kubernetes on this host: shell, log, start and stop",
    ),
    (
        "🐳 Contenedores de este equipo…",
        "🐳 Containers on this computer…",
    ),
    (
        "Docker, Podman y Kubernetes del equipo de este terminal: shell, registro, arrancar y \
         parar",
        "Docker, Podman and Kubernetes on this terminal's host: shell, log, start and stop",
    ),
    (
        "Usar sudo para docker/podman (en «🐳 Contenedores…»)",
        "Use sudo for docker/podman (in \"🐳 Containers…\")",
    ),
    (
        "Para equipos donde el usuario no está en el grupo docker. Se usa «sudo -n»: si sudo \
         pide contraseña, se dice y no se espera",
        "For hosts where the user is not in the docker group. \"sudo -n\" is used: if sudo \
         asks for a password, you are told so and nothing waits for it",
    ),
    // --- src/sync.rs ---
    ("sudo para contenedores", "sudo for containers"),
];
