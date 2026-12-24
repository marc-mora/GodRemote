//! Algoritmos SSH antiguos: la casilla que los permite, lo que se dice cuando
//! no hay nada en común con un servidor y la marca de la conexión que los usa.
//! (Véase `mod.rs`.)

pub(super) const T: super::Table = &[
    // --- src/old_algorithms.rs ---
    ("{name} (antiguo)", "{name} (old)"),
    ("intercambio de claves ({names})", "key exchange ({names})"),
    ("clave del servidor ({names})", "server key ({names})"),
    ("cifrado ({names})", "cipher ({names})"),
    ("integridad ({names})", "integrity ({names})"),
    (
        "El servidor solo admite algoritmos SSH antiguos, y GodRemote no los usa sin tu permiso porque ya no son seguros.",
        "The server only supports old SSH algorithms, and GodRemote does not use them without your permission because they are no longer secure.",
    ),
    (
        "Se permiten en la ficha de ese equipo: «Permitir algoritmos SSH antiguos».",
        "They are allowed in that host's settings: “Allow old SSH algorithms”.",
    ),
    (
        "El servidor solo admite algoritmos SSH antiguos, que ya no son seguros, y la edición «SSH reforzada» no los lleva.",
        "The server only supports old SSH algorithms, which are no longer secure, and the hardened SSH edition does not include them.",
    ),
    (
        "La edición completa sí, si los permites en la ficha de ese equipo.",
        "The full edition does, if you allow them in that host's settings.",
    ),
    (
        "El servidor solo admite algoritmos SSH antiguos. Ese equipo los tiene permitidos, pero la edición «SSH reforzada» no los lleva.",
        "The server only supports old SSH algorithms. They are allowed for that host, but the hardened SSH edition does not include them.",
    ),
    (
        "Para conectarte a él, usa la edición completa.",
        "To connect to it, use the full edition.",
    ),
    (
        "El servidor y GodRemote no tienen algoritmos SSH en común, ni contando los antiguos.",
        "The server and GodRemote have no SSH algorithms in common, not even counting the old ones.",
    ),
    (
        "Se arregla actualizando el servidor o cambiando los que admite.",
        "Updating the server or changing the ones it supports fixes it.",
    ),
    ("Ofrece: {list}.", "It offers: {list}."),
    // --- src/ui/old_algorithms_view.rs ---
    (
        "Ya no son seguros: alguien con medios que esté en la red podría descifrar la conexión o hacerse pasar por el equipo.",
        "They are no longer secure: someone on the network with enough resources could decrypt the connection or impersonate the host.",
    ),
    (
        "Permitir algoritmos SSH antiguos",
        "Allow old SSH algorithms",
    ),
    (
        "Permitir algoritmos SSH antiguos con estos equipos",
        "Allow old SSH algorithms with these hosts",
    ),
    (
        "Vale para los equipos de la carpeta y de sus subcarpetas que no digan otra cosa.",
        "It applies to the hosts in the folder and its subfolders that do not say otherwise.",
    ),
    (
        "Se añaden detrás de los de siempre: {list}. Un equipo que admita algo mejor lo sigue usando.",
        "They are added after the usual ones: {list}. A host that supports something better keeps using it.",
    ),
    (
        "Para equipos viejos que no admiten otra cosa.",
        "For old devices that support nothing else.",
    ),
    (
        "Los permite su carpeta «{folder}».",
        "Its folder “{folder}” allows them.",
    ),
    (
        "Su carpeta «{folder}» los permite, pero aquí no.",
        "Its folder “{folder}” allows them, but not here.",
    ),
    (
        "El salto «{name}» solo admite algoritmos SSH antiguos.",
        "The jump host “{name}” only supports old SSH algorithms.",
    ),
    (
        "«{name}» solo admite algoritmos SSH antiguos.",
        "“{name}” only supports old SSH algorithms.",
    ),
    (
        "Este equipo solo admite algoritmos SSH antiguos.",
        "This host only supports old SSH algorithms.",
    ),
    (
        "Permitirlos en «{name}» y reconectar",
        "Allow them for “{name}” and reconnect",
    ),
    (
        "Permitirlos en este equipo y reconectar",
        "Allow them for this host and reconnect",
    ),
    (
        "Permitirlos solo en esta pestaña y reconectar",
        "Allow them in this tab only and reconnect",
    ),
    (
        "Marca «Permitir algoritmos SSH antiguos» en la ficha de «{name}», donde se puede quitar",
        "Ticks “Allow old SSH algorithms” in the settings of “{name}”, where you can untick it",
    ),
    (
        "Este equipo no está guardado: el permiso se va con la pestaña",
        "This host is not saved: the permission goes away with the tab",
    ),
    (
        "Está en una carpeta compartida y su ficha no se puede cambiar: el permiso se va con la pestaña. Para que se quede, duplica el equipo y permítelos en la copia",
        "It is in a shared folder and its settings cannot be changed: the permission goes away with the tab. To keep it, duplicate the host and allow them in the copy",
    ),
    (
        "Lo genera un inventario y su ficha no se puede cambiar: el permiso se va con la pestaña. Para que se quede, permítelos en la carpeta del inventario",
        "It comes from an inventory and its settings cannot be changed: the permission goes away with the tab. To keep it, allow them in the inventory folder",
    ),
    ("🔓 SSH antiguo", "🔓 Old SSH"),
    (
        "La conexión usa algoritmos SSH antiguos.",
        "The connection uses old SSH algorithms.",
    ),
    // --- src/ui/util.rs ---
    (
        "El permiso para los algoritmos SSH antiguos no va en la orden.",
        "The permission for the old SSH algorithms is not in the command.",
    ),
    // --- src/sync.rs ---
    ("algoritmos SSH antiguos", "old SSH algorithms"),
    // --- src/diagnostics.rs ---
    (
        "Algoritmos SSH antiguos: permitidos",
        "Old SSH algorithms: allowed",
    ),
    (
        "Algoritmos SSH antiguos: permitidos, pero esta edición no los lleva",
        "Old SSH algorithms: allowed, but this edition does not include them",
    ),
];
