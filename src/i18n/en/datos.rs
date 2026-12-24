//! Los datos del usuario entre versiones y entre equipos: dónde buscan las
//! vistas guardadas. (Véase `mod.rs`.)

pub(super) const T: super::Table = &[
    (
        "Buscar también en las carpetas y en las notas",
        "Also search in folders and notes",
    ),
    // (En un conflicto de la sincronización: el nombre del campo.)
    (
        "buscar en las carpetas y en las notas",
        "search in folders and notes",
    ),
    ("detalles de sus pestañas", "details of its tabs"),
    (
        "En el nombre de la carpeta de cada equipo, en el usuario que le da y en sus notas. Las \
         vistas guardadas con la 0.15 no miraban ahí, y siguen igual mientras no lo marques.",
        "In the name of each host's folder, in the user the folder gives it and in its notes. \
         Views saved with 0.15 did not look there, and they stay as they were until you tick \
         this.",
    ),
    (
        "No busca en las carpetas ni en las notas (se cambia en «Editar vista…»)",
        "It does not search in folders or notes (you can change it in “Edit view…”)",
    ),
    (
        "Palabras sueltas: se buscan en el nombre, la dirección, el usuario y las etiquetas.\n\
         #etiqueta: solo los equipos que la tienen, suya o de su carpeta.\n\
         Varias condiciones se suman: deben cumplirse todas.\n\
         Ejemplo: #producción web",
        "Plain words: searched in the name, address, user and tags.\n\
         #tag: only hosts that have that tag, their own or from their folder.\n\
         Several conditions add up: all of them must match.\n\
         Example: #production web",
    ),
];
