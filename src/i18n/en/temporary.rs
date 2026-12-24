//! (Véase `mod.rs`.) Conexiones temporales: el botón de «Nueva sesión», lo
//! que se promete de ellas y lo que dice su diagnóstico.

pub(super) const T: super::Table = &[
    // --- «Nueva sesión» y la ventana de conexión temporal ----------------
    ("⌛ Conexión temporal", "⌛ Temporary connection"),
    (
        "Conecta sin guardar el equipo: no se añade al árbol ni a los recientes, y la contraseña \
         que escribas se olvida al cerrar la pestaña. De la carpeta elegida solo toma los ajustes",
        "Connects without saving the host: it is not added to the tree or the recent list, and \
         the password you type is forgotten when the tab is closed. The chosen folder only \
         provides its settings",
    ),
    ("⏳ No se guarda", "⏳ Not saved"),
    (
        "La conexión vale mientras su pestaña esté abierta: no se reabre al arrancar y la \
         contraseña que escribas se olvida al cerrarla. Sí se guardan la clave del servidor que \
         aceptes y, si los tienes activados, el registro y la grabación de la sesión",
        "The connection lasts while its tab is open: it is not reopened at startup, and the \
         password you type is forgotten when you close it. The server key you accept is saved, \
         and so are the session log and the recording if you have them turned on",
    ),
    (
        "El secreto que da el servidor al activar la verificación en dos pasos: el texto que \
         acompaña al código QR, o la dirección otpauth:// que este contiene. No se guarda en \
         ningún sitio",
        "The secret the server gives you when you enable two-step verification: the text shown \
         next to the QR code, or the otpauth:// address it contains. It is not saved anywhere",
    ),
    // --- La pestaña -------------------------------------------------------
    (
        "Conexión temporal: no está en el árbol ni en los recientes, y la contraseña que \
         escribiste se olvida al cerrar la pestaña",
        "Temporary connection: it is not in the tree or the recent list, and the password you \
         typed is forgotten when the tab is closed",
    ),
    // --- Al conectar ------------------------------------------------------
    (
        "La contraseña que escribiste fue rechazada",
        "The password you typed was rejected",
    ),
    (
        "La contraseña que escribiste o el código de verificación fueron rechazados",
        "The password you typed or the verification code was rejected",
    ),
    // --- El diagnóstico ---------------------------------------------------
    (
        "Contraseña: escrita en la ficha (sin guardar)",
        "Password: typed into the details (not saved)",
    ),
    (
        "Passphrase: escrita en la ficha (sin guardar)",
        "Passphrase: typed into the details (not saved)",
    ),
];
