//! (Véase `mod.rs`.) Lo que se dice al usar sudo por una conexión SSH.

pub(super) const T: super::Table = &[(
    "sudo ha dejado de esperar la contraseña: {detalle}",
    "sudo stopped waiting for the password: {detalle}",
)];
