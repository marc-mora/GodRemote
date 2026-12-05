//! (Véase `mod.rs`.) Perfiles del navegador, reconectar desde la pestaña, campos numéricos y menú del editor.

pub(super) const T: super::Table = &[
    // --- Perfiles del navegador tunelizado ---------------------------------
    (
        "Su navegador está abierto: ciérralo antes de borrar su perfil",
        "Its browser is open: close it before deleting its profile",
    ),
    (
        "Borra los de todos los equipos, menos los de los navegadores que estén abiertos",
        "Deletes every host's profile, except those of browsers that are open",
    ),
    ("Ver y elegir los perfiles", "View and choose the profiles"),
    ("Midiendo los perfiles…", "Measuring the profiles…"),
    ("En total ocupan {tamano}", "They take {tamano} in all"),
    ("Volver a medirlos", "Measure them again"),
    ("Borrar este perfil", "Delete this profile"),
    ("huérfano", "orphan"),
    (
        "Su equipo ya no está en el árbol (perfil {id})",
        "Its host is no longer in the tree (profile {id})",
    ),
    ("más de {tamano}", "more than {tamano}"),
    ("usado el {fecha}", "used on {fecha}"),
    (
        "Perfiles borrados: {n}. Quedan {abiertos} de navegadores abiertos",
        "Profiles deleted: {n}. {abiertos} left, from open browsers",
    ),
    // --- Reconectar desde el menú de la pestaña ----------------------------
    ("🔄 Reconectar", "🔄 Reconnect"),
    ("¿Reconectar «{title}»?", "Reconnect “{title}”?"),
    (
        "Tiene una sesión conectada o transferencias a medias: se cerrará y se volverá a abrir en \
         esta misma pestaña.",
        "It has a connected session or transfers under way: it will be closed and opened again in \
         this same tab.",
    ),
    // --- Menú del botón derecho del editor de ficheros ---------------------
    ("Cortar", "Cut"),
    ("Copiar", "Copy"),
    ("Pegar", "Paste"),
    ("Seleccionar todo", "Select all"),
];
