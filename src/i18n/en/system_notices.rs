//! (Véase `mod.rs`.) Avisos del sistema operativo e informe de caídas.

pub(super) const T: super::Table = &[
    // --- Ajustes de los avisos del sistema ------------------------------------
    ("Avisos del sistema operativo", "System notices"),
    (
        "Avisar también fuera de la ventana, con el escritorio",
        "Also notify outside the window, through the desktop",
    ),
    (
        "Una notificación del sistema cuando pasa algo que merece contarse, para enterarte con \
         GodRemote minimizado o detrás de otra ventana",
        "A system notification when something worth telling happens, so you find out with \
         GodRemote minimized or behind another window",
    ),
    (
        "Solo cuando la ventana de GodRemote no está delante",
        "Only when the GodRemote window is not in front",
    ),
    (
        "Mientras estás delante ya lo cuenta la barra de estado: así no se avisa dos veces",
        "While you are in front of it the status bar already says so, so you are not told twice",
    ),
    ("Avisar de:", "Notify about:"),
    (
        "Cuando termina una orden larga",
        "When a long command finishes",
    ),
    ("Cuando salta un disparador", "When a trigger fires"),
    (
        "Cuando avisa una comprobación, una copia programada o un fichero vigilado",
        "When a check, a scheduled copy or a watched file has something to report",
    ),
    (
        "Cuando termina una transferencia de ficheros",
        "When a file transfer finishes",
    ),
    ("Cuando se pierde una conexión", "When a connection is lost"),
    ("🔔 Probar el aviso", "🔔 Try the notice"),
    (
        "Enseña un aviso de ejemplo, para ver cómo lo pinta este escritorio",
        "Shows a sample notice, to see how this desktop draws it",
    ),
    (
        "Así se ven los avisos del sistema operativo.",
        "This is how system notices look.",
    ),
    (
        "El aviso lleva el nombre de la pestaña y qué ha pasado, y nada más: nunca contraseñas, \
         órdenes ni lo que muestra el terminal. El escritorio puede guardarlo en su historial.",
        "The notice carries the tab name and what happened, and nothing else: never passwords, \
         commands or what the terminal shows. The desktop may keep it in its history.",
    ),
    (
        "Este equipo no tiene con qué enseñarlos: hace falta un escritorio que muestre avisos (en \
         Linux, el programa «notify-send» o «gdbus» y una sesión de escritorio).",
        "This computer has no way to show them: a desktop that displays notices is needed (on \
         Linux, the “notify-send” or “gdbus” program and a desktop session).",
    ),
    // --- Lo que dicen los avisos ----------------------------------------------
    ("Abrir GodRemote", "Open GodRemote"),
    (
        "La orden ha terminado con error (código {code}) tras {time}",
        "The command failed (code {code}) after {time}",
    ),
    (
        "La orden ha terminado tras {time}",
        "The command finished after {time}",
    ),
    (
        "Parece que la orden ha terminado tras {time}",
        "The command seems to have finished after {time}",
    ),
    (
        "Ha saltado el disparador «{nombre}»",
        "The trigger “{nombre}” fired",
    ),
    ("Se ha perdido la conexión", "The connection was lost"),
    (
        "Han terminado las transferencias de ficheros",
        "The file transfers have finished",
    ),
    ("Panel de estado", "Status dashboard"),
    ("Alerta en {equipo}: {que}", "Alert on {equipo}: {que}"),
    ("{n} alertas nuevas", "{n} new alerts"),
    // --- Informe de fallo: el fichero -----------------------------------------
    ("GodRemote: informe de fallo", "GodRemote: crash report"),
    ("Fecha: {when}", "Date: {when}"),
    (
        "Versión: {version} ({edition})",
        "Version: {version} ({edition})",
    ),
    ("Edición completa", "Full edition"),
    ("Edición SSH reforzada", "Hardened SSH edition"),
    ("Sistema: {system} {arch}", "System: {system} {arch}"),
    ("Hilo: {thread}", "Thread: {thread}"),
    ("Mensaje: {message}", "Message: {message}"),
    ("Lugar: {location}", "Place: {location}"),
    ("Traza:", "Backtrace:"),
    ("(traza recortada)", "(backtrace trimmed)"),
    (
        "Este informe se queda en tu equipo: GodRemote no lo envía a ninguna parte.",
        "This report stays on your computer: GodRemote does not send it anywhere.",
    ),
    // --- Informe de fallo: el aviso y la ventana ------------------------------
    (
        "⚠ GodRemote falló la última vez",
        "⚠ GodRemote failed last time",
    ),
    (
        "⚠ GodRemote falló {n} veces",
        "⚠ GodRemote failed {n} times",
    ),
    (
        "Ver el informe de lo que pasó",
        "See the report of what happened",
    ),
    (
        "No volver a avisar de estos informes",
        "Stop announcing these reports",
    ),
    ("Informes de fallo", "Crash reports"),
    ("No hay ningún informe guardado.", "No report is saved."),
    ("Informe {n} de {total}", "Report {n} of {total}"),
    (
        "El informe anterior (más reciente)",
        "The previous report (newer)",
    ),
    (
        "El informe siguiente (más antiguo)",
        "The next report (older)",
    ),
    (
        "Borra este informe del equipo",
        "Deletes this report from this computer",
    ),
    ("🗑 Borrar todos", "🗑 Delete all"),
    ("¿Seguro? Borrar todos", "Sure? Delete all"),
    ("Informe borrado", "Report deleted"),
    (
        "No se pudo borrar el informe",
        "The report could not be deleted",
    ),
    ("{n} informes borrados", "{n} reports deleted"),
    (
        "El informe no se envía a ninguna parte: se queda en tu equipo. Si lo copias para pedir \
         ayuda, míralo antes.",
        "The report is not sent anywhere: it stays on your computer. If you copy it to ask for \
         help, read it first.",
    ),
    ("Se guardan en {ruta}", "They are saved in {ruta}"),
    ("📂 Abrir la carpeta", "📂 Open the folder"),
    (
        "Si GodRemote se cierra solo —o se le cae una tarea de fondo sin llevarse la \
         aplicación— deja un informe con lo que pasó: fecha, versión, sistema y dónde falló. No \
         se envía a ninguna parte, se guarda en tu equipo, y solo los {keep} últimos.",
        "If GodRemote closes on its own —or a background task fails without taking the \
         application down— it leaves a report with what happened: date, version, system and \
         where it failed. It is not sent anywhere, it is saved on your computer, and only the \
         last {keep}.",
    ),
    ("No hay ningún informe", "There are no reports"),
    ("Ver el informe…", "See the report…"),
    ("Ver los {n} informes…", "See the {n} reports…"),
    // --- Nombre del ajuste que se sincroniza ----------------------------------
    ("avisos sistema", "system notices"),
];
