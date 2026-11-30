//! (Véase `mod.rs`.) Terminal: portapapeles remoto (OSC 52), enlaces con texto (OSC 8) y
//! navegación entre órdenes (OSC 133).

pub(super) const T: super::Table = &[
    // --- Portapapeles desde el servidor (OSC 52) ---------------------------
    ("Permitir", "Allow"),
    ("Preguntar", "Ask"),
    ("No permitir", "Don't allow"),
    (
        "El servidor ha copiado {n} caracteres al portapapeles",
        "The server copied {n} characters to the clipboard",
    ),
    (
        "El servidor ha intentado copiar algo al portapapeles; en los ajustes no está permitido",
        "The server tried to copy something to the clipboard; the settings don't allow it",
    ),
    (
        "El servidor ha intentado copiar más de 1 MiB al portapapeles: no se ha copiado",
        "The server tried to copy more than 1 MiB to the clipboard: nothing was copied",
    ),
    (
        "📋 El servidor quiere copiar {n} caracteres al portapapeles",
        "📋 The server wants to copy {n} characters to the clipboard",
    ),
    (
        "(se puede cambiar en ⚙ Ajustes)",
        "(can be changed in ⚙ Settings)",
    ),
    // --- Enlaces con texto (OSC 8) -----------------------------------------
    (
        "⚠ El texto dice «{shown}», pero el enlace lleva a otro sitio",
        "⚠ The text says “{shown}”, but the link goes somewhere else",
    ),
    // --- Órdenes (OSC 133) ---------------------------------------------------
    ("⬆ Ir al indicador anterior", "⬆ Go to the previous prompt"),
    ("⬇ Ir al indicador siguiente", "⬇ Go to the next prompt"),
    ("Ir al indicador anterior", "Go to the previous prompt"),
    ("Ir al indicador siguiente", "Go to the next prompt"),
    ("Ctrl+Mayús+⬆", "Ctrl+Shift+⬆"),
    ("Ctrl+Mayús+⬇", "Ctrl+Shift+⬇"),
    (
        "Copiar la salida de esta orden",
        "Copy the output of this command",
    ),
    (
        "Copiar la salida de la última orden",
        "Copy the output of the last command",
    ),
    (
        "Aún no ha terminado ninguna orden en este terminal",
        "No command has finished in this terminal yet",
    ),
    ("La orden no escribió nada", "The command printed nothing"),
    (
        "Copiada la salida de la orden (1 línea)",
        "Copied the command's output (1 line)",
    ),
    (
        "Copiada la salida de la orden ({n} líneas)",
        "Copied the command's output ({n} lines)",
    ),
    (
        "Solo en la pantalla normal, no en la de un programa como vim o less",
        "Only on the normal screen, not in that of a program such as vim or less",
    ),
    (
        "La shell de este terminal no marca sus órdenes (OSC 133). fish 4 y PowerShell lo hacen \
         solas; para bash y zsh, añade a su fichero de arranque el fragmento de la ayuda \
         («Navegar por las órdenes»).",
        "The shell in this terminal doesn't mark its commands (OSC 133). fish 4 and PowerShell \
         do it on their own; for bash and zsh, add the snippet from the help (“Moving between \
         commands”) to their startup file.",
    ),
    (
        "necesita que la shell marque sus órdenes (OSC 133)",
        "needs the shell to mark its commands (OSC 133)",
    ),
    (
        "La orden terminó bien (código 0)",
        "The command finished successfully (code 0)",
    ),
    (
        "La orden terminó con error (código {code})",
        "The command failed (code {code})",
    ),
    (
        "{shortcut} está reservado para saltar entre las órdenes del terminal",
        "{shortcut} is reserved for moving between the terminal's commands",
    ),
    // --- Ajustes ---------------------------------------------------------------
    (
        "Terminal: portapapeles del servidor y órdenes",
        "Terminal: server clipboard and commands",
    ),
    (
        "Portapapeles desde el servidor (OSC 52)",
        "Clipboard from the server (OSC 52)",
    ),
    (
        "Los programas del servidor (vim, tmux…) pueden poner texto en el portapapeles de este \
         equipo, nunca leerlo. Dentro de tmux hace falta «set -g set-clipboard on» en \
         ~/.tmux.conf",
        "Programs on the server (vim, tmux…) can put text on this computer's clipboard, never \
         read it. Inside tmux, “set -g set-clipboard on” is needed in ~/.tmux.conf",
    ),
    (
        "Marcar en el margen cómo terminó cada orden",
        "Mark in the margin how each command finished",
    ),
    (
        "Verde si terminó bien (código 0) y roja si no. Hace falta que la shell marque sus \
         órdenes (OSC 133)",
        "Green if it finished successfully (code 0), red otherwise. The shell must mark its \
         commands (OSC 133)",
    ),
    (
        "Ctrl+Mayús+⬆ y Ctrl+Mayús+⬇ saltan al indicador anterior y al siguiente, y el menú del \
         botón derecho copia la salida de una orden. Las dos cosas necesitan que la shell marque \
         sus órdenes (OSC 133): fish 4 y PowerShell lo hacen solas; bash y zsh, con un fragmento \
         en su fichero de arranque.",
        "Ctrl+Shift+⬆ and Ctrl+Shift+⬇ jump to the previous and next prompt, and the right-click \
         menu copies a command's output. Both need the shell to mark its commands (OSC 133): \
         fish 4 and PowerShell do it on their own; bash and zsh, with a snippet in their startup \
         file.",
    ),
    // Nombre del ajuste en los conflictos de la sincronización.
    ("integracion terminal", "terminal integration"),
];
