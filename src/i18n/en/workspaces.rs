//! (Véase `mod.rs`.) Espacios de trabajo: conjuntos de pestañas y mosaicos con nombre.

pub(super) const T: super::Table = &[
    // Menú de la barra superior y paleta de órdenes.
    ("📑 Espacios", "📑 Workspaces"),
    (
        "Espacios de trabajo: conjuntos de pestañas con nombre que se abren de golpe",
        "Workspaces: named sets of tabs that open all at once",
    ),
    ("Aún no hay espacios de trabajo", "No workspaces yet"),
    ("al arrancar", "on startup"),
    (
        "💾 Guardar lo abierto como espacio…",
        "💾 Save what is open as a workspace…",
    ),
    (
        "Las pestañas en su orden, la vista dividida y, si quieres, los túneles en marcha y el \
         panel de estado",
        "The tabs in their order, the split view and, if you like, the running tunnels and the \
         status dashboard",
    ),
    ("Gestionar los espacios de trabajo…", "Manage workspaces…"),
    ("Gestionar los espacios de trabajo", "Manage workspaces"),
    (
        "Guardar lo abierto como espacio de trabajo…",
        "Save what is open as a workspace…",
    ),
    (
        "pestañas, vista dividida, túneles y panel de estado",
        "tabs, split view, tunnels and status dashboard",
    ),
    (
        "renombrar, borrar, ordenar, abrir al arrancar",
        "rename, delete, reorder, open on startup",
    ),
    ("Espacio", "Workspace"),
    ("Espacio de trabajo: {nombre}", "Workspace: {nombre}"),
    // Resúmenes.
    ("sin pestañas", "no tabs"),
    ("1 pestaña", "1 tab"),
    ("{n} pestañas", "{n} tabs"),
    ("vista dividida", "split view"),
    ("1 túnel", "1 tunnel"),
    ("{n} túneles", "{n} tunnels"),
    ("panel de estado", "status dashboard"),
    ("{nombre} (ya no existe)", "{nombre} (no longer exists)"),
    ("{nombre} (escritorio remoto)", "{nombre} (remote desktop)"),
    // Leer y escribir el fichero.
    (
        "{n} espacio(s) de trabajo no se han podido leer y se han dejado fuera",
        "{n} workspace(s) could not be read and have been left out",
    ),
    (
        "No se pudieron leer los espacios de trabajo: {error}",
        "Could not read the workspaces: {error}",
    ),
    (
        "No se pudieron guardar los espacios de trabajo: {error}",
        "Could not save the workspaces: {error}",
    ),
    (
        "No se ha escrito {fichero}: está dañado y no se ha podido apartar una copia",
        "{fichero} was not written: it is damaged and a copy of it could not be set aside",
    ),
    (
        "no es un fichero de espacios de trabajo",
        "it is not a workspaces file",
    ),
    (
        "Como mucho se guardan {max} espacios de trabajo",
        "At most {max} workspaces can be saved",
    ),
    // Ajustes.
    (
        "Ahora se abre al arrancar un espacio de trabajo, en lugar de las pestañas de la última \
         vez (se cambia en «📑 Espacios ➡ Gestionar los espacios de trabajo…»).",
        "A workspace now opens on startup instead of the tabs from last time (change it in \
         “📑 Workspaces ➡ Manage workspaces…”).",
    ),
    // Abrir.
    (
        "El espacio de trabajo que se abría al arrancar ya no existe",
        "The workspace that opened on startup no longer exists",
    ),
    (
        "El espacio de trabajo ya no existe",
        "The workspace no longer exists",
    ),
    (
        "No se ha abierto el espacio de trabajo: lo abierto sigue abierto",
        "The workspace was not opened: what was open is still open",
    ),
    (
        "«{nombre}»: el equipo ya no existe",
        "“{nombre}”: the host no longer exists",
    ),
    (
        "«{nombre}»: esta versión no sabe abrir pestañas de tipo «{tipo}»",
        "“{nombre}”: this version cannot open tabs of type “{tipo}”",
    ),
    (
        "un túnel del gestor que ya no existe",
        "a tunnel manager tunnel that no longer exists",
    ),
    ("túnel «{name}»: {error}", "tunnel “{name}”: {error}"),
    (
        "el panel de estado de una vista que ya no existe",
        "the status dashboard of a saved view that no longer exists",
    ),
    (
        "el panel de estado de una carpeta que ya no existe",
        "the status dashboard of a folder that no longer exists",
    ),
    (
        "Espacio de trabajo «{nombre}» abierto",
        "Workspace “{nombre}” opened",
    ),
    (
        "«{nombre}»: se ha saltado lo que ya no existe o no se puede abrir: {lista}",
        "“{nombre}”: skipped what no longer exists or cannot be opened: {lista}",
    ),
    ("Abrir «{nombre}»", "Open “{nombre}”"),
    (
        "Ya hay una pestaña abierta.",
        "There is already a tab open.",
    ),
    (
        "Ya hay {n} pestañas abiertas.",
        "There are already {n} tabs open.",
    ),
    ("Añadir a lo abierto", "Add to what is open"),
    (
        "Lo abierto se queda y el espacio se abre a su lado",
        "What is open stays, and the workspace opens next to it",
    ),
    ("Cerrar lo abierto y abrir", "Close what is open and open"),
    (
        "Si alguna pestaña tiene una sesión conectada, se pregunta antes de cerrarla",
        "If a tab has a connected session, you are asked before it is closed",
    ),
    // Guardar.
    (
        "Guardar lo abierto como espacio de trabajo",
        "Save what is open as a workspace",
    ),
    ("Como espacio nuevo:", "As a new workspace:"),
    ("nombre, p. ej. Guardia", "name, e.g. On call"),
    ("Encima de uno que ya existe:", "Over an existing one:"),
    ("Se guardará:", "What will be saved:"),
    (
        "Ninguna pestaña que se pueda reabrir.",
        "No tab that can be reopened.",
    ),
    ("1 pestaña, en este orden:", "1 tab, in this order:"),
    ("{n} pestañas, en este orden:", "{n} tabs, in this order:"),
    ("Activa: {pestana}", "Active: {pestana}"),
    ("Vista dividida: {mosaico}", "Split view: {mosaico}"),
    ("Sin vista dividida.", "No split view."),
    ("todos los terminales", "all terminals"),
    (
        "{pestanas} (columnas automáticas)",
        "{pestanas} (automatic columns)",
    ),
    ("{pestanas} ({n} columnas)", "{pestanas} ({n} columns)"),
    (
        "Los túneles del gestor en marcha (no hay ninguno)",
        "The running tunnel manager tunnels (there are none)",
    ),
    (
        "Los túneles del gestor en marcha: {lista}",
        "The running tunnel manager tunnels: {lista}",
    ),
    (
        "Se inician al abrir el espacio",
        "They start when the workspace is opened",
    ),
    (
        "El panel de estado abierto: {panel}",
        "The open status dashboard: {panel}",
    ),
    (
        "El panel de estado abierto (no hay ninguno)",
        "The open status dashboard (there is none)",
    ),
    (
        "⚠ No se guardarán (no se pueden reabrir):",
        "⚠ Will not be saved (they cannot be reopened):",
    ),
    (
        "contenedor: no se puede reabrir",
        "container: it cannot be reopened",
    ),
    ("servidor X integrado", "built-in X server"),
    ("editor de ficheros remotos", "remote file editor"),
    (
        "conexión rápida o enlace: no es un equipo guardado",
        "quick connection or link: not a saved host",
    ),
    ("no se puede reabrir", "it cannot be reopened"),
    ("todos los equipos", "all hosts"),
    (
        "No hay nada abierto que se pueda guardar.",
        "Nothing open can be saved.",
    ),
    ("Sustituir «{nombre}»", "Replace “{nombre}”"),
    ("Ponle un nombre", "Give it a name"),
    (
        "Ya hay un espacio de trabajo con ese nombre: elige otro, o guárdalo encima de él",
        "There is already a workspace with that name: choose another one, or save over it",
    ),
    (
        "Espacio de trabajo «{nombre}» guardado",
        "Workspace “{nombre}” saved",
    ),
    // Gestionar.
    ("Espacios de trabajo", "Workspaces"),
    (
        "Un espacio de trabajo es un conjunto de pestañas con nombre que se abre de golpe: sus \
         pestañas en su orden, la vista dividida y, si se guardaron, los túneles del gestor y el \
         panel de estado.",
        "A workspace is a named set of tabs that opens all at once: its tabs in their order, the \
         split view and, if they were saved, the tunnel manager tunnels and the status dashboard.",
    ),
    (
        "Aún no hay espacios de trabajo. Abre las pestañas que quieras y pulsa «Guardar lo \
         abierto como espacio nuevo…».",
        "No workspaces yet. Open the tabs you want and press “Save what is open as a new \
         workspace…”.",
    ),
    (
        "💾 Guardar lo abierto como espacio nuevo…",
        "💾 Save what is open as a new workspace…",
    ),
    (
        "Al abrir el último: {aviso}",
        "When the last one was opened: {aviso}",
    ),
    ("▶ Abrir", "▶ Open"),
    ("Abrir sus pestañas", "Open its tabs"),
    ("Sin pestañas", "No tabs"),
    (
        "Ya hay un espacio de trabajo con ese nombre",
        "There is already a workspace with that name",
    ),
    (
        "⟳ Actualizar con lo abierto ahora",
        "⟳ Update with what is open now",
    ),
    (
        "Sustituye sus pestañas por las que hay abiertas ahora (se puede revisar antes de \
         guardar)",
        "Replaces its tabs with the ones open now (you can review them before saving)",
    ),
    ("✏ Renombrar", "✏ Rename"),
    ("Subir", "Move up"),
    ("Bajar", "Move down"),
    ("🗑 Borrar", "🗑 Delete"),
    (
        "Abrir este espacio al arrancar",
        "Open this workspace on startup",
    ),
    (
        "Mientras esté elegido, al arrancar se abre este espacio en lugar de las pestañas de la \
         última vez",
        "While it is chosen, this workspace opens on startup instead of the tabs from last time",
    ),
    (
        "⚠ 1 pestaña es de un equipo que ya no existe: se saltará",
        "⚠ 1 tab belongs to a host that no longer exists: it will be skipped",
    ),
    (
        "⚠ {n} pestañas son de equipos que ya no existen: se saltarán",
        "⚠ {n} tabs belong to hosts that no longer exist: they will be skipped",
    ),
    (
        "¿Borrar «{nombre}»? Lo que tenga abierto no se cierra.",
        "Delete “{nombre}”? Whatever of it is open is not closed.",
    ),
    ("Borrar", "Delete"),
    (
        "Espacio de trabajo «{nombre}» borrado",
        "Workspace “{nombre}” deleted",
    ),
    // Línea de órdenes.
    (
        "«{nombre}» no es un nombre de espacio de trabajo válido",
        "“{nombre}” is not a valid workspace name",
    ),
    (
        "Falta el nombre del espacio de trabajo detrás de {opcion}",
        "The workspace name is missing after {opcion}",
    ),
    (
        "un espacio de trabajo guardado, por su nombre (también --workspace)",
        "a saved workspace, by its name (also --espacio)",
    ),
    ("--espacio \"Nombre\"", "--workspace \"Name\""),
    (
        "No hay ningún espacio de trabajo que se llame «{nombre}»",
        "There is no workspace called “{nombre}”",
    ),
    (
        "Hay {n} espacios de trabajo que se llaman «{nombre}»: cambia el nombre de alguno en \
         «Gestionar los espacios de trabajo»",
        "There are {n} workspaces called “{nombre}”: rename one of them in “Manage workspaces”",
    ),
    // Sincronización y copia de seguridad.
    ("Espacio de trabajo «{name}»", "Workspace “{name}”"),
    ("pestañas", "tabs"),
    ("pestaña activa", "active tab"),
    ("paneles de estado", "status dashboards"),
    ("espacio al arrancar", "startup workspace"),
    (
        "la ventana de los espacios de trabajo",
        "the workspaces window",
    ),
    ("los espacios de trabajo", "the workspaces"),
];
