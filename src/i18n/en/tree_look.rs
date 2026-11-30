//! (Véase `mod.rs`.) Árbol de equipos: arrastrar a carpetas, colores y marcas de protocolo y salto.

pub(super) const T: super::Table = &[
    // Marca de salto y avisos al soltar
    ("Por salto: {hops}", "Via jump host: {hops}"),
    (
        "Saltos de la carpeta «{folder}»",
        "Jump hosts from folder “{folder}”",
    ),
    (
        "Lo que arrastrabas ya no está en el árbol",
        "What you were dragging is no longer in the tree",
    ),
    (
        "No se puede mover una carpeta dentro de sí misma",
        "A folder cannot be moved into itself",
    ),
    ("Esto no se puede mover", "This cannot be moved"),
    (
        "En esa carpeta no se puede meter nada",
        "Nothing can be put in that folder",
    ),
    // Colores
    ("Color", "Color"),
    ("Gris", "Gray"),
    ("Sin color", "No color"),
    (
        "Sin color propio, un equipo toma el de su carpeta (la más cercana que tenga uno)",
        "With no color of its own, a host takes its folder's (the nearest one that has a color)",
    ),
    ("Color propio para su pestaña", "Custom color for its tab"),
    (
        "Sin color propio se usa el de la carpeta «{folder}».",
        "With no color of its own, the one from folder “{folder}” is used.",
    ),
    // Ajustes
    ("Árbol de equipos", "Host tree"),
    (
        "Marcar en el árbol el protocolo y los equipos que conectan por salto",
        "Mark the protocol and the hosts that connect via a jump host in the tree",
    ),
    (
        "Una etiqueta pequeña (RDP, VNC, FTP…) delante de los equipos que no son SSH, y una \
         marca en los que conectan a través de saltos, propios o de su carpeta. El color de \
         carpetas y equipos se ve siempre",
        "A small label (RDP, VNC, FTP…) before the hosts that are not SSH, and a mark on \
         those that connect through jump hosts, their own or their folder's. Folder and host \
         colors are always shown",
    ),
    ("marcas arbol", "tree marks"),
];
