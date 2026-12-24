//! Los buscadores de equipos: el del árbol, el de los desplegables y los
//! filtros que también miran las etiquetas. (Véase `mod.rs`.)

pub(super) const T: super::Table = &[
    ("🔍 Equipo o #etiqueta…", "🔍 Host or #tag…"),
    ("🔍 Equipo, estado o #etiqueta…", "🔍 Host, status or #tag…"),
    ("🔍 Nombre o #etiqueta…", "🔍 Name or #tag…"),
    (
        "🔍 Título, grupo, usuario o #etiqueta…",
        "🔍 Title, group, user or #tag…",
    ),
    ("No hay equipos que elegir", "There are no hosts to choose"),
    (
        "También puedes buscar por #etiqueta.",
        "You can also search by #tag.",
    ),
    (
        "Una #etiqueta tiene que estar escrita entera.",
        "A #tag has to be typed in full.",
    ),
];
