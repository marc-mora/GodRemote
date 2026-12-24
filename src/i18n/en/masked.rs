//! (Véase `mod.rs`.) Lo que sale en lugar de lo que tapa el modo
//! presentación (`crate::mask`), y lo que se dice cuando algo no se enseña.

pub(super) const T: super::Table = &[
    // --- Marcadores ---------------------------------------------------------
    ("credencial-{n}", "credential-{n}"),
    ("vista-{n}", "view-{n}"),
    ("espacio-{n}", "workspace-{n}"),
    ("pestaña-{n}", "tab-{n}"),
    // --- En las ventanas ----------------------------------------------------
    (
        "Vista guardada: enseña los equipos que cumplen su búsqueda, estén en la carpeta que estén",
        "Saved view: shows the hosts that match its search, whatever folder they are in",
    ),
];
