//! (Véase `mod.rs`.) «Teclear» en los escritorios remotos: el portapapeles o
//! la contraseña del equipo, tecla a tecla.

pub(super) const T: super::Table = &[
    ("Teclear", "Type"),
    (
        "Escribe en el equipo remoto, como si lo teclearas, el portapapeles o la contraseña. \
         Sirve donde no se puede pegar: la pantalla de inicio de sesión, la consola de una \
         máquina virtual…",
        "Types the clipboard or the password on the remote host, as if you were pressing the \
         keys. It works where you can't paste: the login screen, a virtual machine's console…",
    ),
    ("El portapapeles", "The clipboard"),
    (
        "Teclea el texto que haya en el portapapeles local. Al acabar no pulsa Intro.",
        "Types the text in the local clipboard. It doesn't press Enter at the end.",
    ),
    ("La contraseña de este equipo", "This host's password"),
    ("La contraseña de este equipo…", "This host's password…"),
    (
        "Teclea la contraseña con la que se entra en este equipo, sin enseñarla. Antes, pon el \
         cursor en el campo de la contraseña. Al acabar no pulsa Intro.",
        "Types the password used to log in to this host, without showing it. Put the cursor in \
         the password field first. It doesn't press Enter at the end.",
    ),
    (
        "El baúl está bloqueado: antes de teclearla se pide desbloquearlo.",
        "The vault is locked: you'll be asked to unlock it before typing.",
    ),
    (
        "Para teclear la contraseña de este equipo, desbloquea el baúl.",
        "To type this host's password, unlock the vault.",
    ),
    (
        "En el baúl no hay ninguna contraseña de este equipo",
        "There is no password for this host in the vault",
    ),
    ("⏹ Parar", "⏹ Stop"),
    (
        "Deja de teclear (también con Escape)",
        "Stops typing (Escape does too)",
    ),
    ("Tecleando la contraseña…", "Typing the password…"),
    ("Tecleando… {percent}", "Typing… {percent}"),
    (
        "{done} de {total} caracteres",
        "{done} of {total} characters",
    ),
    (
        "Se ha dejado de teclear al cambiar de pestaña",
        "Typing stopped when you switched tabs",
    ),
    (
        "No se ha tecleado nada: has cambiado de pestaña",
        "Nothing was typed: you switched tabs",
    ),
    (
        "El portapapeles está vacío o no tiene texto",
        "The clipboard is empty or has no text",
    ),
    (
        "El portapapeles tiene {chars} caracteres y como mucho se teclean {max} de una vez: \
         cópialo por partes",
        "The clipboard has {chars} characters and at most {max} are typed at a time: copy it in \
         parts",
    ),
    (
        "Algún carácter no se ha podido teclear: el equipo remoto no lo admite",
        "Some characters could not be typed: the remote host doesn't support them",
    ),
    // La pregunta antes de un texto largo o de varias líneas.
    ("Teclear el portapapeles", "Type the clipboard"),
    (
        "Son {chars} caracteres: se tarda {time} en teclearlos.",
        "It has {chars} characters: typing them takes {time}.",
    ),
    (
        "Son {chars} caracteres en {n} líneas: se tarda {time} en teclearlos, y en cada salto de \
         línea se pulsa Intro.",
        "It has {chars} characters in {n} lines: typing them takes {time}, and every line break \
         presses Enter.",
    ),
    ("un segundo", "one second"),
    ("unos {n} segundos", "about {n} seconds"),
    ("unos {n} minutos", "about {n} minutes"),
    ("… y {n} líneas más", "… and {n} more lines"),
    ("Cancelar", "Cancel"),
    ("Intro teclea · Esc cancela", "Enter types it · Esc cancels"),
];
