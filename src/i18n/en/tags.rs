//! Etiquetas, favoritos, recientes y vistas guardadas del árbol de equipos.
//! (Véase `mod.rs`.)

pub(super) const T: super::Table = &[
    // --- El buscador del árbol ------------------------------------------
    (
        "Palabras sueltas: se buscan en el nombre, la dirección, el usuario, la carpeta, las \
         etiquetas y las notas.\n\
         #etiqueta: solo los equipos que la tienen, suya o de su carpeta.\n\
         Varias condiciones se suman: deben cumplirse todas.\n\
         Ejemplo: #producción web",
        "Plain words: searched in the name, address, user, folder, tags and notes.\n\
         #tag: only hosts that have that tag, their own or from their folder.\n\
         Several conditions add up: all of them must match.\n\
         Example: #production web",
    ),
    (
        "Guardar esta búsqueda como vista: una carpeta virtual, arriba del árbol, que se \
         rellena sola con los equipos que la cumplan",
        "Save this search as a view: a virtual folder, above the tree, that fills itself with \
         the hosts that match it",
    ),
    // --- Secciones de arriba del árbol ----------------------------------
    ("⭐ Favoritos", "⭐ Favorites"),
    ("🕘 Recientes", "🕘 Recent"),
    ("Vaciar la lista de recientes", "Clear the recent list"),
    ("Conexión rápida · {protocol}", "Quick connect · {protocol}"),
    ("➕ Guardar como equipo…", "➕ Save as a host…"),
    ("Quitar de recientes", "Remove from recent"),
    ("⭐ Añadir a favoritos", "⭐ Add to favorites"),
    ("Quitar de favoritos", "Remove from favorites"),
    (
        "Ningún equipo cumple su búsqueda.",
        "No host matches its search.",
    ),
    (
        "Vista guardada: enseña los equipos que cumplen «{query}», estén en la carpeta que estén",
        "Saved view: shows the hosts that match \"{query}\", whatever folder they are in",
    ),
    ("✏ Editar vista…", "✏ Edit view…"),
    ("🗑 Eliminar vista…", "🗑 Delete view…"),
    ("🔎 Nueva vista…", "🔎 New view…"),
    (
        "Una búsqueda guardada con nombre: una carpeta virtual que se rellena sola con los \
         equipos que la cumplan",
        "A saved search with a name: a virtual folder that fills itself with the hosts that \
         match it",
    ),
    // --- Editor de una vista --------------------------------------------
    ("Nueva vista", "New view"),
    ("Editar vista", "Edit view"),
    ("Búsqueda", "Search"),
    ("p. ej. Todo producción", "e.g. All production"),
    ("p. ej. #producción web", "e.g. #production web"),
    (
        "Ahora la cumplen {n} equipo(s).",
        "{n} host(s) match it right now.",
    ),
    (
        "La vista solo enseña los equipos: siguen en sus carpetas, y entran o salen de ella \
         solos cuando cambian.",
        "The view only shows the hosts: they stay in their folders, and enter or leave it on \
         their own when they change.",
    ),
    (
        "Escribe qué busca la vista: palabras o #etiquetas",
        "Type what the view searches for: words or #tags",
    ),
    (
        "No caben más vistas (máximo {max})",
        "There is no room for more views (at most {max})",
    ),
    ("Vista «{name}» guardada", "View \"{name}\" saved"),
    (
        "No se pudieron guardar las vistas: {error}",
        "Could not save the views: {error}",
    ),
    (
        "No se pudieron leer las vistas: {error}",
        "Could not read the views: {error}",
    ),
    ("Eliminar vista", "Delete view"),
    (
        "Se eliminará la vista «{name}». Sus equipos no se tocan: la vista solo los enseñaba.",
        "The view \"{name}\" will be deleted. Its hosts are not touched: the view only showed \
         them.",
    ),
    // --- Etiquetas y favorito en las fichas -----------------------------
    ("Etiquetas", "Tags"),
    ("Etiquetas: {tags}", "Tags: {tags}"),
    (
        "Etiquetas para sus equipos: {tags}",
        "Tags for its hosts: {tags}",
    ),
    (
        "producción, bbdd… (con comas o espacios)",
        "production, db… (commas or spaces)",
    ),
    (
        "Ya se usa en otros equipos: clic para ponérsela",
        "Already used by other hosts: click to add it",
    ),
    (
        "De la carpeta «{folder}»: {tags}",
        "From the folder \"{folder}\": {tags}",
    ),
    (
        "Texto libre para buscar y agrupar equipos: en el buscador del árbol, #etiqueta \
         encuentra los que la llevan",
        "Free text to search and group hosts: in the tree search box, #tag finds the ones that \
         carry it",
    ),
    ("⭐ Favorito", "⭐ Favorite"),
    (
        "Los favoritos se enseñan también arriba del árbol, siempre a mano",
        "Favorites are also shown above the tree, always at hand",
    ),
    (
        "Las llevan todos los equipos de la carpeta y de sus subcarpetas, además de las suyas",
        "Every host in the folder and its subfolders carries them, in addition to its own",
    ),
    // --- Ejecutar en varios equipos y panel de estado, sobre una vista ---
    ("la vista «{name}»", "the view \"{name}\""),
    (
        "Ningún equipo SSH cumple esta vista.",
        "No SSH host matches this view.",
    ),
    // --- Sincronización y copia de seguridad ------------------------------
    ("las vistas guardadas", "the saved views"),
    ("etiquetas", "tags"),
    ("favorito", "favorite"),
    ("búsqueda", "search"),
    ("Vista «{name}»", "View \"{name}\""),
    ("el editor de vistas", "the view editor"),
];
