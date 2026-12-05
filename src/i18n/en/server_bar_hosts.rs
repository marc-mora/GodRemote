//! (Véase `mod.rs`.) Barra del servidor: configuración por equipo y avisos a la vista.

pub(super) const T: super::Table = &[
    // --- La barra: botón ⚙ y su menú (`src/ui/server_bar.rs`) ---
    ("Usa la configuración general", "Uses the general settings"),
    (
        "Esta barra tiene configuración propia, solo para este equipo",
        "This bar has its own settings, for this host only",
    ),
    (
        "Esta barra usa la configuración de la carpeta «{carpeta}»",
        "This bar uses the settings of the folder “{carpeta}”",
    ),
    ("Botón derecho: más opciones", "Right-click: more options"),
    (
        "Configurar la barra de este equipo…",
        "Configure this host's bar…",
    ),
    ("Volver a la general", "Back to the general settings"),
    (
        "Volver a la de la carpeta «{carpeta}»",
        "Back to the settings of the folder “{carpeta}”",
    ),
    ("Configuración general…", "General settings…"),
    // --- Resumen de avisos (`src/ui/server_bar/summary.rs`, `src/monitor/alerts.rs`) ---
    (
        "Por encima de los umbrales de la barra:",
        "Above the bar's thresholds:",
    ),
    (
        "Umbrales: aviso desde {aviso}, error desde {error}",
        "Thresholds: warning from {aviso}, error from {error}",
    ),
    (
        "Disco {ruta}: {uso} usado (no está en la lista de rutas de la barra)",
        "Disk {ruta}: {uso} used (not in the bar's list of paths)",
    ),
    ("Disco {ruta}: {uso} usado", "Disk {ruta}: {uso} used"),
    (
        "CPU: {uso} (lleva un rato así)",
        "CPU: {uso} (for a while now)",
    ),
    (
        "Carga: {carga} ({uso} por núcleo)",
        "Load: {carga} ({uso} per core)",
    ),
    ("Memoria: {uso} en uso", "Memory: {uso} in use"),
    ("Intercambio (swap): {uso} en uso", "Swap: {uso} in use"),
    // --- Ventana de la barra (`src/ui/server_bar/hosts.rs`) ---
    (
        "Esta es la configuración general: la usan los equipos que no tienen la suya \
         propia. Para cambiar solo la de un equipo, pulsa ⚙ en su barra o abre su ficha.",
        "These are the general settings: hosts without their own use them. To change \
         just one host's, click ⚙ on its bar or open its details.",
    ),
    (
        "Con configuración propia: {equipos} equipo(s) y {carpetas} carpeta(s).",
        "With their own settings: {equipos} host(s) and {carpetas} folder(s).",
    ),
    (
        "Ahora usa la configuración general.",
        "Currently uses the general settings.",
    ),
    (
        "Ahora usa su configuración propia.",
        "Currently uses its own settings.",
    ),
    (
        "Ahora usa la de la carpeta «{carpeta}».",
        "Currently uses the settings of the folder “{carpeta}”.",
    ),
    (
        "La configuración propia de este equipo no se puede cambiar (es de una carpeta \
         compartida o de un inventario, o ya no está en el árbol); la general, sí.",
        "This host's own settings can't be changed (it belongs to a shared folder or an \
         inventory, or it's no longer in the tree); the general settings can.",
    ),
    (
        "Lo que cambies aquí se guarda solo para este equipo, salvo que lo apliques a todos.",
        "What you change here is saved for this host only, unless you apply it to all.",
    ),
    ("Guardar solo para este equipo", "Save for this host only"),
    ("Los demás equipos no cambian", "Other hosts don't change"),
    (
        "Guardar para la carpeta «{carpeta}»",
        "Save for the folder “{carpeta}”",
    ),
    (
        "La usan los equipos de la carpeta y de sus subcarpetas que no tengan la suya \
         propia (este, también)",
        "Used by the hosts in the folder and its subfolders that don't have their own \
         (this one too)",
    ),
    ("Aplicar a todos los equipos", "Apply to all hosts"),
    (
        "Lo guarda como configuración general (⚙ Ajustes), la que usan los equipos sin la \
         suya propia. Este equipo seguirá usando la de la carpeta «{carpeta}».",
        "Saves it as the general settings (⚙ Settings), used by hosts without their own. \
         This host will keep using the settings of the folder “{carpeta}”.",
    ),
    (
        "Lo guarda como configuración general (⚙ Ajustes), la que usan los equipos sin la \
         suya propia. Este equipo deja la suya y pasa a usar la de la carpeta «{carpeta}».",
        "Saves it as the general settings (⚙ Settings), used by hosts without their own. \
         This host drops its own and switches to the settings of the folder “{carpeta}”.",
    ),
    (
        "Lo guarda como configuración general (⚙ Ajustes), la que usan los equipos sin la \
         suya propia; este equipo vuelve a usarla",
        "Saves it as the general settings (⚙ Settings), used by hosts without their own; \
         this host goes back to using them",
    ),
    (
        "Quita la configuración propia de este equipo",
        "Removes this host's own settings",
    ),
    ("Avisos a la vista", "Warnings at a glance"),
    (
        "Resumirlos al final de la barra",
        "Summarize them at the end of the bar",
    ),
    (
        "Lo que pase del color de aviso o del de error (discos, CPU, memoria, carga…) se \
         ve al final de la barra, a la derecha: los dos más graves y «+N» por los demás",
        "Whatever goes past the warning or error color (disks, CPU, memory, load…) shows \
         at the end of the bar, on the right: the two most serious ones and \"+N\" for the \
         rest",
    ),
    (
        "También de los demás discos montados",
        "Also for the other mounted disks",
    ),
    (
        "Aunque no estén en la lista de rutas. Se repasan todos más o menos una vez por \
         minuto, sin contar lo que no son discos (tmpfs, overlay, squashfs, los de solo \
         lectura…)",
        "Even if they aren't in the list of paths. They're all checked about once a \
         minute, leaving out what isn't a disk (tmpfs, overlay, squashfs, read-only \
         ones…)",
    ),
    (
        "Discos: {discos} · cada {n} s · aviso desde {aviso}, error desde {error}",
        "Disks: {discos} · every {n} s · warning from {aviso}, error from {error}",
    ),
    // Ficha del equipo y de la carpeta.
    ("Barra del servidor", "Server info bar"),
    (
        "Usar la de la carpeta «{carpeta}»",
        "Use the settings of the folder “{carpeta}”",
    ),
    ("Usar la general", "Use the general settings"),
    ("Propia de este equipo", "This host's own"),
    (
        "Rutas, datos y umbrales solo para este equipo (también se cambian con ⚙ en su \
         barra).",
        "Paths, data and thresholds for this host only (they can also be changed with ⚙ \
         on its bar).",
    ),
    (
        "Configuración de la barra del servidor para estos equipos",
        "Server info bar settings for these hosts",
    ),
    (
        "Rutas vigiladas, datos y umbrales de la barra de los equipos de la carpeta y de \
         sus subcarpetas que no tengan la suya propia; sin ella, la general de ⚙ Ajustes",
        "Watched paths, data and thresholds of the bar for the hosts in the folder and its \
         subfolders that don't have their own; without it, the general one from ⚙ \
         Settings",
    ),
    // Avisos al guardar.
    (
        "Barra de «{equipo}» guardada solo para este equipo",
        "Bar of “{equipo}” saved for this host only",
    ),
    (
        "Barra guardada para los equipos de la carpeta «{carpeta}»",
        "Bar saved for the hosts in the folder “{carpeta}”",
    ),
    (
        "Barra guardada como configuración general (para todos los equipos sin la suya \
         propia)",
        "Bar saved as the general settings (for all hosts without their own)",
    ),
    (
        "«{equipo}» vuelve a usar la barra de la carpeta «{carpeta}»",
        "“{equipo}” goes back to the bar of the folder “{carpeta}”",
    ),
    (
        "«{equipo}» vuelve a usar la configuración general de la barra",
        "“{equipo}” goes back to the general bar settings",
    ),
    // --- Sincronización: nombre del campo (`src/sync.rs`) ---
    ("barra del servidor", "server info bar"),
];
