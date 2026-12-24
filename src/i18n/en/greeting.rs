//! (Véase `mod.rs`.) La felicitación de Navidad y de Año Nuevo.

pub(super) const T: super::Table = &[
    // Para quitarla, y en la paleta de órdenes.
    (
        "Pulsa una tecla o haz clic para seguir",
        "Press a key or click to continue",
    ),
    ("No volver a mostrar", "Don't show again"),
    (
        "La felicitación no volverá a salir.",
        "The greeting won't show up again.",
    ),
    (
        "No se ha podido guardar que la felicitación no vuelva a salir: {error}",
        "Couldn't save that the greeting shouldn't show up again: {error}",
    ),
    (
        "Ver la felicitación de Navidad",
        "Show the Christmas greeting",
    ),
    ("hasta el 31 de diciembre", "until December 31"),
    (
        "Ver la felicitación de Año Nuevo",
        "Show the New Year greeting",
    ),
    ("hasta el 9 de enero", "until January 9"),
    (
        "Ver la felicitación de estas fechas",
        "Show the holiday greeting",
    ),
    // Navidad.
    ("ssh navidad@polo-norte", "ssh christmas@north-pole"),
    ("navidad@polo-norte:~$ ", "christmas@north-pole:~$ "),
    ("make arbol", "make tree"),
    (
        "Conectado a polo-norte (25.12.20.26), puerto 25.",
        "Connected to north-pole (12.25.20.26), port 25.",
    ),
    ("Huella: {huella}", "Host key: {huella}"),
    (
        "Último acceso: 25 de diciembre de 2025 desde chimenea",
        "Last login: Thu Dec 25 2025 from chimney",
    ),
    (
        "Compilando ramas [{barra}] {porcentaje} %",
        "Building branches [{barra}] {porcentaje}%",
    ),
    (
        "0 errores, 0 avisos, 3 regalos.",
        "0 errors, 0 warnings, 3 gifts.",
    ),
    ("¡Feliz Navidad!", "Merry Christmas!"),
    (
        "Que la guardia sea tranquila y las copias, restaurables.",
        "May your on-call be quiet and your backups restorable.",
    ),
    (
        "gpg: Firma correcta de «GodRemote»",
        "gpg: Good signature from \"GodRemote\"",
    ),
    // Año Nuevo.
    ("¡Feliz 2027!", "Happy 2027!"),
    ("2026 terminó con código 0", "2026 exited with code 0"),
    ("2027 en marcha (0x7EB)", "2027 up and running (0x7EB)"),
];
