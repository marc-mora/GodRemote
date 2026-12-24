//! Un servidor que ha cambiado de clave o de certificado: la pregunta, los
//! errores de lo que no pregunta y lo que dice el diagnóstico. (Véase
//! `mod.rs`.)

pub(super) const T: super::Table = &[
    // --- src/changed_key.rs ---
    (
        "La clave del servidor no es la que tenías guardada, así que no se ha conectado: o se ha reinstalado, o alguien se hace pasar por él. Conéctate a él a mano para comparar las huellas y decidir",
        "The server's key is not the one you had saved, so the connection was stopped: either it was reinstalled, or someone is impersonating it. Connect to it by hand to compare the fingerprints and decide",
    ),
    (
        "El certificado del servidor no es el que tenías guardado, así que no se ha conectado: o se ha renovado, o alguien se hace pasar por él. Conéctate a él a mano para comparar las huellas y decidir",
        "The server's certificate is not the one you had saved, so the connection was stopped: either it was renewed, or someone is impersonating the server. Connect to it by hand to compare the fingerprints and decide",
    ),
    (
        "No se ha conectado: la clave del servidor no es la que tenías guardada y no la has sustituido. Si vuelves a conectar, se te preguntará otra vez",
        "Not connected: the server's key is not the one you had saved and you did not replace it. If you connect again, you will be asked again",
    ),
    (
        "No se ha conectado: el certificado del servidor no es el que tenías guardado y no lo has sustituido. Si vuelves a conectar, se te preguntará otra vez",
        "Not connected: the server's certificate is not the one you had saved and you did not replace it. If you connect again, you will be asked again",
    ),
    (
        "La clave que enseña el servidor está marcada como revocada (@revoked) en known_hosts, así que no se puede aceptar. Pregunta a quien lo administra",
        "The key shown by the server is marked as revoked (@revoked) in known_hosts, so it cannot be accepted. Ask whoever manages it",
    ),
    (
        "No se ha conectado: la clave nueva del servidor no se ha podido guardar",
        "Not connected: the server's new key could not be saved",
    ),
    (
        "No se ha conectado: el certificado nuevo del servidor no se ha podido guardar",
        "Not connected: the server's new certificate could not be saved",
    ),
    (
        "Clave del servidor sustituida por la nueva",
        "Server key replaced with the new one",
    ),
    (
        "Certificado del servidor sustituido por el nuevo",
        "Server certificate replaced with the new one",
    ),
    // --- src/known_hosts.rs ---
    ("no se puede escribir en {path}", "cannot write to {path}"),
    ("es de solo lectura", "it is read-only"),
    // --- src/ui/changed_key_view.rs ---
    (
        "Ha cambiado la clave de «{name}»",
        "The key of “{name}” has changed",
    ),
    (
        "Ha cambiado el certificado de «{name}»",
        "The certificate of “{name}” has changed",
    ),
    (
        "Es un salto: se pasa por él para llegar a otro equipo.",
        "It is a jump host, used to reach another host.",
    ),
    (
        "La conexión se ha parado antes de enviar ninguna contraseña. Compara las huellas:",
        "The connection was stopped before sending any password. Compare the fingerprints:",
    ),
    ("Guardada", "Saved"),
    ("Recibida", "Received"),
    (
        "Puede ser por dos cosas:",
        "There are two possible reasons:",
    ),
    (
        "El equipo se ha reinstalado o ha cambiado de clave.",
        "The host was reinstalled or changed its key.",
    ),
    (
        "El equipo se ha reinstalado o ha renovado su certificado.",
        "The host was reinstalled or renewed its certificate.",
    ),
    (
        "Si lo sabes, o quien lo administra te confirma la huella recibida, puedes sustituir la guardada.",
        "If you know it did, or whoever manages it confirms the received fingerprint, you can replace the saved one.",
    ),
    (
        "Alguien se está haciendo pasar por él.",
        "Someone is impersonating it.",
    ),
    (
        "Se quedaría con tu contraseña y vería todo lo que hagas. Si no esperabas este cambio, cancela y pregunta a quien lo administra.",
        "They would get your password and see everything you do. If you did not expect this change, cancel and ask whoever manages it.",
    ),
    (
        "Al sustituirla, se recuerda el certificado recibido en vez del anterior.",
        "If you replace it, the received certificate is remembered instead of the previous one.",
    ),
    (
        "Al sustituirla dejan de valer todas las claves que hubiera de este equipo en known_hosts, el fichero que también usa el ssh del sistema. Lo demás no se toca, y antes se guarda una copia al lado, en known_hosts.old.",
        "If you replace it, every key saved for this host in known_hosts, the file that the system's ssh also uses, stops being valid. Nothing else is touched, and a copy is saved next to it first, as known_hosts.old.",
    ),
    ("Sustituir y conectar", "Replace and connect"),
    // --- src/ui/mod.rs ---
    (
        "Comprueba la huella con el administrador del servidor. Si confías, se recordará y se avisará si cambia.",
        "Check the fingerprint with the server administrator. If you trust it, it will be remembered and you will be warned if it changes.",
    ),
    // --- src/diagnostics ---
    (
        "La guardada en known_hosts es otra: {fingerprint}",
        "The one saved in known_hosts is different: {fingerprint}",
    ),
    (
        "Pregunta al administrador si la clave ha cambiado. Si es así, conéctate a ese equipo: se te enseñarán las dos huellas y podrás sustituir la guardada. Si no, no conectes.",
        "Ask the administrator whether the key has changed. If it has, connect to that host: you will be shown both fingerprints and you can replace the saved one. If not, do not connect.",
    ),
    (
        "Está marcada como revocada (@revoked) en known_hosts",
        "It is marked as revoked (@revoked) in known_hosts",
    ),
    (
        "Alguien ha marcado esa clave como no válida: GodRemote no la acepta, y el ssh del sistema tampoco.",
        "Someone marked that key as not valid: neither GodRemote nor the system's ssh accepts it.",
    ),
    (
        "Pregunta al administrador del servidor qué clave tiene que enseñar.",
        "Ask the server's administrator which key it should show.",
    ),
    (
        "El guardado para este equipo es otro: {fingerprint}",
        "The one saved for this host is different: {fingerprint}",
    ),
    (
        "Pregunta al administrador si el certificado ha cambiado. Si es así, conéctate a ese equipo: se te enseñarán las dos huellas y podrás sustituir el guardado. Si no, no conectes.",
        "Ask the administrator whether the certificate has changed. If it has, connect to that host: you will be shown both fingerprints and you can replace the saved one. If not, do not connect.",
    ),
];
