//! (Véase `mod.rs`.) SFTP: soltar dentro de una carpeta del otro servidor.

pub(super) const T: super::Table = &[
    (
        "El origen y el destino son la misma carpeta del mismo servidor: no hay nada que copiar",
        "The source and the destination are the same folder on the same host: there is nothing \
         to copy",
    ),
    (
        "No se puede copiar «{name}» dentro de sí misma",
        "\"{name}\" cannot be copied into itself",
    ),
];
