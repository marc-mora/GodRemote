//! (Véase `mod.rs`.) Atajos de teclado personalizables y copiar/pegar en el terminal.

pub(super) const T: super::Table = &[
    // --- src/keymap.rs ---
    ("Abrir la paleta de órdenes", "Open the command palette"),
    ("Pestaña siguiente", "Next tab"),
    ("Pestaña anterior", "Previous tab"),
    ("Copiar lo seleccionado", "Copy the selection"),
    (
        "interrumpir la orden en marcha",
        "interrupt the running command",
    ),
    (
        "terminar la entrada; en la shell, salir",
        "end the input; in the shell, exit",
    ),
    (
        "en bash, borrar la palabra anterior",
        "in bash, delete the previous word",
    ),
    (
        "en bash, escribir tal cual la tecla siguiente",
        "in bash, type the next key literally",
    ),
    (
        "suspender la orden en marcha",
        "suspend the running command",
    ),
    ("limpiar la pantalla", "clear the screen"),
    (
        "buscar en el historial de la shell",
        "search the shell's history",
    ),
    (
        "salir de nano, órdenes de emacs",
        "exit nano, emacs commands",
    ),
    (
        "una tecla de control de la shell y de los programas",
        "a control key for the shell and programs",
    ),
    (
        "en bash y en emacs, las órdenes con Alt (Alt+B y Alt+F mueven por palabras)",
        "in bash and emacs, the Alt commands (Alt+B and Alt+F move by words)",
    ),
    (
        "moverse por palabras o por líneas en la shell y en los editores",
        "moving by words or lines in the shell and in editors",
    ),
    (
        "recorrer el historial del terminal",
        "scrolling the terminal's history",
    ),
    (
        "las teclas de función las usan programas como mc o htop",
        "function keys are used by programs such as mc or htop",
    ),
    (
        "{shortcut} lo usa el terminal ({uso}): desde ahora ya no le llegará al programa del \
         servidor.",
        "The terminal uses {shortcut} ({uso}): from now on it will no longer reach the program on \
         the server.",
    ),
    (
        "Como vale en toda la aplicación, tampoco llegará a los escritorios remotos ni a los \
         campos de texto.",
        "As it works across the whole application, it will not reach remote desktops or text \
         fields either.",
    ),
    (
        "El atajo {shortcut} ya lo usa el snippet «{nombre}» (cámbiaselo en ⚡ Snippets)",
        "The shortcut {shortcut} is already used by the snippet “{nombre}” (change it in ⚡ \
         Snippets)",
    ),
    ("RePág", "PgUp"),
    ("AvPág", "PgDn"),
    ("Supr", "Del"),
    ("Inicio", "Home"),
    ("Fin", "End"),
    ("Intro", "Enter"),
    ("Barra espaciadora", "Space"),
    ("Retroceso", "Backspace"),
    // --- src/macros.rs ---
    ("Ctrl derecho", "Right Ctrl"),
    // --- src/ui/keymap_view.rs ---
    (
        "Desactivados, esas combinaciones llegan al terminal o al escritorio remoto. Los atajos \
         del terminal (buscar, indicadores, copiar y pegar, otra consola) no dependen de esto",
        "When off, those combinations go to the terminal or the remote desktop. The terminal's \
         shortcuts (search, prompts, copy and paste, another console) do not depend on this",
    ),
    ("Atajos de teclado", "Keyboard shortcuts"),
    (
        "El botón derecho pega en el terminal",
        "Right-click pastes in the terminal",
    ),
    (
        "Como en PuTTY. Lo pegado pasa por la misma protección de pegado de varias líneas; el \
         menú del terminal se abre entonces con Ctrl+clic derecho. Si el programa del servidor \
         usa el ratón (htop, mc…), el botón derecho sigue siendo suyo; con Mayús, vuelve a ser \
         del terminal",
        "As in PuTTY. What is pasted goes through the same multi-line paste safeguard; the \
         terminal's menu then opens with Ctrl+right-click. If the program on the server uses the \
         mouse (htop, mc…), the right button is still its own; with Shift, it goes back to the \
         terminal",
    ),
    (
        "Copiar al seleccionar en el terminal",
        "Copy on select in the terminal",
    ),
    (
        "Al soltar el ratón tras seleccionar, lo seleccionado se copia al portapapeles",
        "When you release the mouse after selecting, the selection is copied to the clipboard",
    ),
    (
        "Hecho: «{accion}» con {shortcut}",
        "Done: “{accion}” with {shortcut}",
    ),
    ("En toda la aplicación", "Across the application"),
    (
        "En el terminal (con el foco en él)",
        "In the terminal (when it has the focus)",
    ),
    ("Restablecer todos", "Reset all"),
    (
        "Vuelve a los atajos de fábrica",
        "Go back to the default shortcuts",
    ),
    (
        "«Cambiar…» espera la combinación siguiente (Esc cancela); ➕ añade otra a la acción y × \
         la quita. Una combinación que usa el terminal (Ctrl+W, Ctrl+V…) deja de llegarle; \
         pulsada con el Ctrl de la derecha, solo vale con ese Ctrl y con el izquierdo sigue \
         llegando al terminal. Los snippets no pueden usar las que tengan las acciones.",
        "“Change…” waits for the next combination (Esc cancels); ➕ adds another one to the action \
         and × removes it. A combination the terminal uses (Ctrl+W, Ctrl+V…) stops reaching it; \
         pressed with the right-hand Ctrl, it only works with that Ctrl and with the left one it \
         still reaches the terminal. Snippets cannot use the ones the actions have.",
    ),
    (
        "También lo tiene «{accion}»: actúa la primera de la lista",
        "“{accion}” has it too: the first one in the list wins",
    ),
    (
        "También lo tiene el snippet «{nombre}»",
        "The snippet “{nombre}” has it too",
    ),
    (
        "Pulsa después la combinación nueva",
        "Then press the new combination",
    ),
    ("Añadir otra combinación", "Add another combination"),
    ("De fábrica: {shortcuts}", "Default: {shortcuts}"),
    (
        "Caracteres de palabra (doble clic)",
        "Word characters (double-click)",
    ),
    (
        "Doble clic en el terminal selecciona una palabra: letras, números y estos caracteres, \
         para coger de una vez rutas, direcciones (usuario@servidor:/ruta) e IP. Triple clic, la \
         línea entera; arrastrando después se amplía de palabra en palabra. Si el programa del \
         servidor usa el ratón, con Mayús",
        "Double-clicking in the terminal selects a word: letters, digits and these characters, \
         so that paths, addresses (user@server:/path) and IPs are taken whole. Triple-click, the \
         whole line; dragging afterwards extends word by word. If the program on the server uses \
         the mouse, with Shift",
    ),
    // --- Otros sitios que enseñan los atajos asignados ---
    (
        "Buscar en el terminal y su historial",
        "Search the terminal and its scrollback",
    ),
    ("(sin atajo)", "(no shortcut)"),
    (
        "{previous} y {next} saltan al indicador anterior y al siguiente, y el menú del botón \
         derecho copia la salida de una orden. Las dos cosas necesitan que la shell marque sus \
         órdenes (OSC 133): fish 4 y PowerShell lo hacen solas; bash y zsh, con un fragmento en \
         su fichero de arranque.",
        "{previous} and {next} jump to the previous and next prompt, and the right-click menu \
         copies a command's output. Both need the shell to mark its commands (OSC 133): fish 4 \
         and PowerShell do it on their own; bash and zsh, with a snippet in their startup file.",
    ),
    // Nombre del ajuste en los conflictos de la sincronización.
    ("teclado", "keyboard"),
];
