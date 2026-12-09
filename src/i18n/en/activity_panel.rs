//! (Véase `mod.rs`.) Panel de actividad: lo que está pasando ahora mismo.

pub(super) const T: super::Table = &[
    // La ventana y su resumen.
    ("⏱ Actividad", "⏱ Activity"),
    ("Panel de actividad", "Activity panel"),
    ("⏱ Panel de actividad", "⏱ Activity panel"),
    (
        "Panel de actividad: lo que está pasando ahora",
        "Activity panel: what is happening now",
    ),
    (
        "lo que está pasando ahora mismo, todo junto",
        "what is happening right now, all together",
    ),
    ("abrir el panel de actividad", "open the activity panel"),
    ("Nada en marcha ahora mismo", "Nothing running right now"),
    ("1 cosa en marcha", "1 thing running"),
    ("{n} cosas en marcha", "{n} things running"),
    ("1 ha fallado", "1 failed"),
    ("{n} han fallado", "{n} failed"),
    ("Solo lo que corre", "Only what is running"),
    ("🗑 Limpiar lo terminado", "🗑 Clear what finished"),
    (
        "Quita de la lista lo que ya acabó y lo que falló",
        "Removes from the list what has finished and what failed",
    ),
    ("No hay nada que contar.", "Nothing to report."),
    (
        "Todo lo que GodRemote tiene en marcha en segundo plano: transferencias del explorador, \
         túneles, ficheros seguidos y vigilados, copias programadas, el panel de estado y los \
         navegadores. Lo que acaba bien se va de la lista al minuto; lo que falla se queda hasta \
         que lo quites. Nada de esto se guarda al cerrar.",
        "Everything GodRemote has running in the background: file explorer transfers, tunnels, \
         followed and watched files, scheduled copies, the status dashboard and browsers. What \
         ends well leaves the list after a minute; what fails stays until you remove it. None of \
         this is saved when you close.",
    ),
    // El menú 🛠 Herramientas.
    ("⏱ Actividad…", "⏱ Activity…"),
    ("⏱ Actividad… (1 en marcha)", "⏱ Activity… (1 running)"),
    ("⏱ Actividad… ({n} en marcha)", "⏱ Activity… ({n} running)"),
    (
        "Todo lo que GodRemote tiene en marcha en segundo plano, en una sola lista: \
         transferencias, túneles, ficheros seguidos y vigilados, copias programadas, \
         comprobaciones y navegadores",
        "Everything GodRemote has running in the background, in a single list: transfers, \
         tunnels, followed and watched files, scheduled copies, checks and browsers",
    ),
    // El contador de la barra de estado.
    ("⏱ 1 en marcha", "⏱ 1 running"),
    ("⏱ {n} en marcha", "⏱ {n} running"),
    ("⏱ 1 con fallo", "⏱ 1 failed"),
    ("⏱ {n} con fallo", "⏱ {n} failed"),
    (
        "⏱ {n} en marcha · {f} con fallo",
        "⏱ {n} running · {f} failed",
    ),
    (
        "Pulsa para abrir el panel de actividad",
        "Click to open the activity panel",
    ),
    (
        "1 cosa en marcha. Pulsa para abrir el panel de actividad",
        "1 thing running. Click to open the activity panel",
    ),
    (
        "{n} cosas en marcha. Pulsa para abrir el panel de actividad",
        "{n} things running. Click to open the activity panel",
    ),
    // Qué clase de cosa es cada fila.
    ("Transferencia", "Transfer"),
    ("Subida", "Upload"),
    ("Túnel", "Tunnel"),
    ("Navegador", "Browser"),
    ("Fichero seguido", "Followed file"),
    ("Fichero vigilado", "Watched file"),
    ("Copia programada", "Scheduled copy"),
    ("Panel de estado", "Status dashboard"),
    ("Orden en varios equipos", "Command on several hosts"),
    ("Difusión", "Broadcast"),
    // Las filas: lo que lleva, cómo va y qué se puede hacer.
    ("{n} s", "{n} s"),
    ("{n} min", "{n} min"),
    ("{h} h {m} min", "{h} h {m} min"),
    ("{nombre} · {n} en total", "{nombre} · {n} in total"),
    ("{n} ficheros", "{n} files"),
    ("Ha terminado", "Finished"),
    ("Falló: {motivo}", "Failed: {motivo}"),
    ("⏹ Parar", "⏹ Stop"),
    ("➡ Ir", "➡ Go"),
    ("Quitarlo de la lista", "Remove it from the list"),
    ("Ir a su pestaña", "Go to its tab"),
    ("Abrir el gestor de túneles", "Open the tunnel manager"),
    ("Abrir los ficheros vigilados", "Open the watched files"),
    ("Abrir las copias programadas", "Open the scheduled copies"),
    ("Abrir el panel de estado", "Open the status dashboard"),
    ("Cancelar la transferencia", "Cancel the transfer"),
    ("Detener el túnel", "Stop the tunnel"),
    ("Cerrar el navegador", "Close the browser"),
    ("Dejar de seguir el fichero", "Stop following the file"),
    ("Cancelar esta pasada", "Cancel this run"),
    ("Dejar de vigilar", "Stop watching"),
    ("Interrumpir lo que quede", "Stop what is left"),
    ("Apagar la difusión", "Turn off broadcast"),
    ("Pararlo", "Stop it"),
    // Lo que dice cada fuente de lo suyo.
    (
        "{n} fichero(s) no se pudieron copiar",
        "{n} file(s) could not be copied",
    ),
    ("Iniciando…", "Starting…"),
    ("Reconectando…", "Reconnecting…"),
    ("Navegador tunelizado", "Tunnelled browser"),
    ("Abriendo el navegador…", "Opening the browser…"),
    (
        "SOCKS5 en 127.0.0.1:{puerto}",
        "SOCKS5 on 127.0.0.1:{puerto}",
    ),
    ("Mirando el fichero…", "Looking at the file…"),
    ("Cancelando…", "Cancelling…"),
    ("Vigilando {n} equipo(s)", "Watching {n} host(s)"),
    ("{n} equipo(s) con alertas", "{n} host(s) with alerts"),
    ("{n} comprobación(es) en fallo", "{n} check(s) failing"),
    ("Orden en {n} equipo(s)", "Command on {n} host(s)"),
    ("{ok} bien, {bad} con error", "{ok} fine, {bad} with errors"),
    ("{bad} equipo(s) con error", "{bad} host(s) with errors"),
    (
        "Escribiendo en {n} terminal(es)",
        "Typing in {n} terminal(s)",
    ),
    ("este equipo", "this computer"),
];
