//! Salidas agrupadas de «Ejecutar en varios equipos» y comprobaciones
//! programadas del panel de estado. (Véase `mod.rs`.)

pub(super) const T: super::Table = &[
    // --- Ejecutar en varios equipos: salidas agrupadas ---------------------
    ("Agrupar las salidas iguales", "Group identical outputs"),
    (
        "Enseña una vez cada salida distinta, con los equipos que la han dado, y en qué líneas se apartan los demás de la mayoritaria. Al comparar no cuentan los espacios al final de línea ni las líneas vacías finales",
        "Shows each different output once, with the hosts that gave it, and the lines where the others differ from the majority. Trailing spaces and trailing empty lines are ignored when comparing",
    ),
    ("1 equipo", "1 host"),
    ("{n} equipos", "{n} hosts"),
    ("{title} (mayoritario)", "{title} (majority)"),
    ("{estado} · {equipos}", "{estado} · {equipos}"),
    ("Equipos: {lista}", "Hosts: {lista}"),
    ("Ver la salida entera", "Show the whole output"),
    (
        "El informe agrupado: cada salida distinta una vez, con sus equipos y sus diferencias",
        "The grouped report: each different output once, with its hosts and its differences",
    ),
    (
        "Guarda el informe agrupado en un fichero de texto",
        "Saves the grouped report to a text file",
    ),
    (
        "demasiado grande para compararla línea a línea",
        "too large to compare line by line",
    ),
    (
        "la misma salida que el grupo mayoritario",
        "same output as the majority group",
    ),
    (
        "{added} línea(s) de más y {removed} de menos respecto al grupo mayoritario",
        "{added} line(s) added and {removed} missing vs. the majority group",
    ),
    (
        "(grupo mayoritario: los demás se comparan con él)",
        "(majority group: the others are compared with it)",
    ),
    (
        "(demasiado grande para compararla línea a línea con la del grupo mayoritario: va entera)",
        "(too large to compare line by line with the majority group's: shown whole)",
    ),
    (
        "(+ solo en estos equipos, - solo en el grupo mayoritario)",
        "(+ only on these hosts, - only in the majority group)",
    ),
    ("  … {n} línea(s) iguales", "  … {n} identical line(s)"),
    ("salida entera", "whole output"),
    // --- Panel de estado: comprobaciones programadas ------------------------
    ("comprobación", "check"),
    ("Comprobaciones programadas", "Scheduled checks"),
    ("☑ Comprobaciones", "☑ Checks"),
    ("☑ Comprobaciones ({n})", "☑ Checks ({n})"),
    ("Comprobaciones ({n})", "Checks ({n})"),
    (
        "Órdenes propias que se ejecutan cada cierto tiempo en los equipos y dicen si algo está bien o mal",
        "Your own commands that run periodically on the hosts and tell whether something is right or wrong",
    ),
    (
        "Órdenes propias que el panel ejecuta cada cierto tiempo en los equipos SSH de una carpeta y de sus subcarpetas, por la conexión que ya tiene con cada uno, para saber si algo está bien o mal. Cada una es una columna de la tabla.",
        "Your own commands that the dashboard runs periodically on the SSH hosts of a folder and its subfolders, over the connection it already has with each one, to tell whether something is right or wrong. Each one is a column of the table.",
    ),
    (
        "Las comprobaciones han cambiado desde fuera de este panel (por la sincronización): las nuevas no se ejecutarán hasta recargar (🔄)",
        "The checks have changed outside this dashboard (through sync): the new ones will not run until you reload (🔄)",
    ),
    ("1 comprobación en fallo", "1 check failing"),
    ("{n} comprobaciones en fallo", "{n} checks failing"),
    (
        "Aún no hay ninguna. Crea una o parte de un ejemplo.",
        "None yet. Create one or start from an example.",
    ),
    (
        "Elige una comprobación de la lista, crea una nueva o parte de un ejemplo.",
        "Choose a check from the list, create a new one or start from an example.",
    ),
    ("{carpeta} · desactivada", "{carpeta} · disabled"),
    ("(nueva)", "(new)"),
    ("{nombre} · sin guardar", "{nombre} · unsaved"),
    ("➕ Nueva", "➕ New"),
    ("Ejemplos", "Examples"),
    (
        "Rellena una comprobación de ejemplo, para retocarla y guardarla",
        "Fills in an example check, for you to adjust and save",
    ),
    ("el título de su columna", "its column title"),
    (
        "Si la orden no ha terminado en este tiempo, se da por fallida y se para",
        "If the command has not finished in this time, it counts as failed and is stopped",
    ),
    ("Se da por buena si", "Passes if"),
    (
        "Se busca tal cual, con sus mayúsculas, en lo que escriba la orden",
        "Searched as is, case-sensitive, in what the command writes",
    ),
    (
        "Se compara con el primer número suelto de la salida (con punto o coma decimal)",
        "Compared with the first standalone number in the output (with a decimal point or comma)",
    ),
    ("Avisar tras", "Notify after"),
    ("fallos seguidos", "failures in a row"),
    (
        "Un solo fallo puede ser un tropiezo: se ve en la tabla, pero no se avisa hasta que se repite. Tras un fallo la comprobación se repite antes (al minuto, como mucho) para confirmarlo",
        "A single failure may be a hiccup: it shows in the table, but there is no notice until it happens again. After a failure the check is repeated sooner (within a minute at most) to confirm it",
    ),
    ("Activa", "Enabled"),
    (
        "Se ejecuta sola en cada equipo, sin terminal, como «ssh equipo 'orden'»: tiene que terminar por sí misma y no preguntar nada. Lo que escriba se enseña como texto, recortado.",
        "It runs by itself on each host, without a terminal, like “ssh host 'command'”: it must finish on its own and not ask for anything. What it writes is shown as text, trimmed.",
    ),
    (
        "Hasta que no se guarda, la comprobación no se ejecuta en ningún equipo",
        "Until it is saved, the check does not run on any host",
    ),
    ("¿Eliminarla?", "Delete it?"),
    ("Sí, eliminar", "Yes, delete"),
    ("cambios sin guardar", "unsaved changes"),
    ("Falta la orden", "The command is missing"),
    (
        "Falta el texto que se busca en la salida",
        "The text to look for in the output is missing",
    ),
    ("Segundo plano", "Background"),
    (
        "Seguir vigilando con la ventana cerrada",
        "Keep watching with the window closed",
    ),
    (
        "Al cerrar la ventana, el panel sigue conectado a los equipos, ejecutando las comprobaciones y avisando, mientras GodRemote siga abierto: un indicador en la barra de estado lo recuerda y vuelve a abrir la ventana. Con GodRemote cerrado no se vigila nada",
        "When the window is closed, the dashboard stays connected to the hosts, running the checks and notifying, as long as GodRemote is open: an indicator in the status bar shows it and reopens the window. Nothing is watched while GodRemote is closed",
    ),
    (
        "Las comprobaciones se ejecutan mientras el panel de la carpeta esté abierto. Con esta opción, al cerrar su ventana sigue trabajando en segundo plano mientras GodRemote siga abierto (un indicador en la barra de estado lo dice y vuelve a abrirla). Con GodRemote cerrado no se vigila nada.",
        "Checks run while the folder's dashboard is open. With this option, closing its window keeps it working in the background as long as GodRemote is open (an indicator in the status bar says so and reopens it). Nothing is watched while GodRemote is closed.",
    ),
    // Ejemplos que se añaden con un clic.
    ("Servicio de systemd activo", "Active systemd service"),
    ("Puerto local a la escucha", "Local port listening"),
    (
        "Espacio ocupado en un directorio",
        "Space used in a directory",
    ),
    ("nginx activo", "nginx active"),
    ("puerto 5432", "port 5432"),
    ("espacio en /var", "space in /var"),
    // Condiciones y su juicio.
    ("el código de salida es 0", "the exit code is 0"),
    (
        "la salida contiene el texto",
        "the output contains the text",
    ),
    (
        "la salida no contiene el texto",
        "the output does not contain the text",
    ),
    (
        "el primer número de la salida es menor que",
        "the first number in the output is less than",
    ),
    (
        "el primer número de la salida es mayor que",
        "the first number in the output is greater than",
    ),
    ("terminó sin código de salida", "ended without an exit code"),
    (
        "la salida contiene «{texto}»",
        "the output contains “{texto}”",
    ),
    (
        "la salida no contiene «{texto}»",
        "the output does not contain “{texto}”",
    ),
    (
        "la orden no se pudo ejecutar (código {code})",
        "the command could not be run (code {code})",
    ),
    (
        "la salida no trae ningún número",
        "the output has no number",
    ),
    ("{n} es menor que {limite}", "{n} is less than {limite}"),
    (
        "{n} no es menor que {limite}",
        "{n} is not less than {limite}",
    ),
    ("{n} es mayor que {limite}", "{n} is greater than {limite}"),
    (
        "{n} no es mayor que {limite}",
        "{n} is not greater than {limite}",
    ),
    ("No se pudo lanzar la orden", "Could not start the command"),
    (
        "el servidor no contestó a tiempo",
        "the server did not answer in time",
    ),
    // Avisos.
    (
        "{check}: vuelve a estar bien ({detalle})",
        "{check}: OK again ({detalle})",
    ),
    (
        "{check}: {detalle} ({n} fallos seguidos)",
        "{check}: {detalle} ({n} failures in a row)",
    ),
    // En la tabla y al pasar el ratón.
    (
        "Comprobación «{nombre}»: {estado}",
        "Check “{nombre}”: {estado}",
    ),
    ("las {hora}", "{hora}"),
    ("el {fecha} a las {hora}", "{fecha} at {hora}"),
    (
        "no se sabe (no hay conexión con el equipo)",
        "unknown (no connection to the host)",
    ),
    ("aún no se ha ejecutado", "not run yet"),
    (
        "no se sabe (no se pudo ejecutar: {motivo})",
        "unknown (could not run: {motivo})",
    ),
    ("bien desde {cuando}", "OK since {cuando}"),
    ("mal desde {cuando}", "failing since {cuando}"),
    (
        "ha fallado {n} vez/veces seguidas (se avisa al llegar a {m})",
        "failed {n} time(s) in a row (notice at {m})",
    ),
    (
        "Cada {cada} · tiempo máximo {maximo} s · buena si {condicion}",
        "Every {cada} · time limit {maximo} s · passes if {condicion}",
    ),
    (
        "Última ejecución: {hora} · {detalle}",
        "Last run: {hora} · {detalle}",
    ),
    ("Última salida:", "Last output:"),
    (
        "☑ Repetir sus comprobaciones ahora",
        "☑ Run its checks again now",
    ),
    (
        "Las ejecuta ya, sin esperar a que les toque",
        "Runs them now, without waiting for their turn",
    ),
    // Vigilar con la ventana cerrada: indicador de la barra de estado.
    ("📊 Vigilando {n} equipo(s)", "📊 Watching {n} host(s)"),
    ("📊 1 equipo con alertas", "📊 1 host with alerts"),
    ("📊 {n} equipos con alertas", "📊 {n} hosts with alerts"),
    ("📊 1 comprobación en fallo", "📊 1 check failing"),
    ("📊 {n} comprobaciones en fallo", "📊 {n} checks failing"),
    (
        "El panel de estado sigue vigilando en segundo plano (pulsa para abrirlo; botón derecho para dejar de vigilar). Con GodRemote cerrado no se vigila nada",
        "The status dashboard keeps watching in the background (click to open it; right-click to stop watching). Nothing is watched while GodRemote is closed",
    ),
    ("📊 Abrir el panel", "📊 Open the dashboard"),
    ("⏹ Dejar de vigilar", "⏹ Stop watching"),
    (
        "El panel de estado sigue vigilando en segundo plano: el indicador 📊 de la barra de estado vuelve a abrirlo",
        "The status dashboard keeps watching in the background: the 📊 indicator in the status bar reopens it",
    ),
];
