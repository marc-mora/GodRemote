//! (Véase `mod.rs`.) Barra de estado: túnel activo y favorito, y avisos a la derecha.

pub(super) const T: super::Table = &[
    // El túnel de la barra de estado: su estado…
    ("En marcha", "Running"),
    ("Iniciando…", "Starting…"),
    ("Fallido", "Failed"),
    ("Reconectando…", "Reconnecting…"),
    // …y lo que se puede hacer con él.
    ("🔀 {n} túneles en marcha", "🔀 {n} tunnels running"),
    ("Favorito de la barra", "Status bar favorite"),
    ("En marcha ahora mismo", "Running right now"),
    ("Pulsa para iniciarlo", "Click to start it"),
    ("Pulsa para detenerlo", "Click to stop it"),
    ("⭐ Fijar en la barra", "⭐ Pin to the bar"),
    ("Quitar de la barra", "Remove from the bar"),
    ("🔀 Gestor de túneles…", "🔀 Tunnel manager…"),
    (
        "Ningún túnel en marcha. Pulsa para abrir el gestor de túneles; allí puedes marcar uno \
         como favorito para tenerlo siempre aquí",
        "No tunnels running. Click to open the tunnel manager; there you can mark one as a \
         favorite to always have it here",
    ),
    (
        "Pulsa para abrir el gestor de túneles; marca uno como favorito para tenerlo siempre aquí",
        "Click to open the tunnel manager; mark one as a favorite to always have it here",
    ),
    // El favorito, en el gestor de túneles.
    (
        "Es el que sale en la barra de estado",
        "This is the one shown in the status bar",
    ),
    (
        "El favorito sale siempre a la izquierda de la barra de estado, para iniciarlo o pararlo \
         de un clic. Solo uno puede serlo.",
        "The favorite is always shown on the left of the status bar, to start or stop it with one \
         click. Only one tunnel can be the favorite.",
    ),
];
