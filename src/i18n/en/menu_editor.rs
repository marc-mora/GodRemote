//! (Véase `mod.rs`.) Menú de la barra superior personalizable, con grupos.

pub(super) const T: super::Table = &[
    ("Acerca de", "About"),
    // Nombre del ajuste en la sincronización (src/sync.rs)
    ("barra superior", "top bar"),
    // La barra (src/ui/menu_bar.rs)
    ("Grupo sin nombre", "Unnamed group"),
    ("Grupo vacío", "Empty group"),
    ("Ahora no se puede usar", "Not available right now"),
    // Acciones que antes solo estaban en los menús de la barra
    ("Nuevo snippet…", "New snippet…"),
    (
        "Grabar un snippet tecleando en el terminal activo",
        "Record a snippet by typing in the active terminal",
    ),
    (
        "Detener la grabación y guardar el snippet…",
        "Stop recording and save the snippet…",
    ),
    ("grabando", "recording"),
    (
        "Contenedores de este equipo…",
        "Containers on this computer…",
    ),
    (
        "Contenedores del equipo de este terminal…",
        "Containers on this terminal's host…",
    ),
    (
        "Abrir la carpeta de las grabaciones",
        "Open the recordings folder",
    ),
    (
        "Cambiar la contraseña maestra del baúl…",
        "Change the vault master password…",
    ),
    // ⚙ Ajustes → Menú (src/ui/menu_editor.rs)
    ("Menú", "Menu"),
    (
        "Los botones de la barra de arriba: su orden, grupos con nombre que se abren como menús \
         (un grupo dentro de otro es un submenú) y los que prefieras no ver. Lo oculto sigue a \
         mano en la paleta de órdenes.",
        "The buttons of the top bar: their order, named groups that open as menus (a group \
         inside another one is a submenu) and the ones you would rather not see. Hidden ones \
         are still at hand in the command palette.",
    ),
    ("Organizar la barra de arriba", "Arrange the top bar"),
    ("➕ Nuevo grupo…", "➕ New group…"),
    (
        "Un menú con nombre en la barra, para meter dentro otros botones",
        "A named menu in the bar, to put other buttons into",
    ),
    ("➕ Acción…", "➕ Action…"),
    (
        "Una de las acciones de la paleta de órdenes, como botón",
        "One of the actions of the command palette, as a button",
    ),
    ("➕ Separador", "➕ Separator"),
    (
        "Una raya entre botones, o entre las entradas de un grupo",
        "A line between buttons, or between the entries of a group",
    ),
    (
        "Separador añadido al final de la barra: arrástralo a su sitio.",
        "Separator added at the end of the bar: drag it to its place.",
    ),
    (
        "¿Volver a la barra de fábrica? Se pierden los grupos, las acciones añadidas y lo oculto.",
        "Go back to the default bar? Groups, added actions and hidden items are lost.",
    ),
    ("Volver a la de fábrica", "Go back to the default"),
    (
        "La barra vuelve a ser la de fábrica.",
        "The bar is back to the default one.",
    ),
    ("Volver a la barra de fábrica", "Go back to the default bar"),
    (
        "⚙ Ajustes está dentro de un grupo oculto: sale al final de la barra, para que siempre \
         esté a mano.",
        "⚙ Settings is inside a hidden group: it shows at the end of the bar, so that it is \
         always at hand.",
    ),
    (
        "Arrastra cada elemento para cambiarlo de sitio; suéltalo en medio de un grupo para \
         meterlo dentro. Con el botón derecho, más opciones. La casilla lo muestra u oculta.",
        "Drag each item to move it; drop it on the middle of a group to put it inside. Right \
         click for more options. The checkbox shows or hides it.",
    ),
    ("Cambiar el nombre del grupo", "Rename the group"),
    ("Nuevo grupo", "New group"),
    (
        "Nombre, p. ej. «Configuraciones»",
        "Name, e.g. “Configuration”",
    ),
    ("Grupo «{nombre}» cambiado.", "Group “{nombre}” changed."),
    (
        "Grupo «{nombre}» creado al final de la barra: mete dentro lo que quieras.",
        "Group “{nombre}” created at the end of the bar: put whatever you want into it.",
    ),
    ("Buscar una acción…", "Search for an action…"),
    (
        "Añadirla al final de la barra",
        "Add it at the end of the bar",
    ),
    (
        "Se añade al final de la barra: arrástrala después a su sitio o a un grupo.",
        "It is added at the end of the bar: then drag it to its place or into a group.",
    ),
    (
        "«{accion}» añadida al final de la barra.",
        "“{accion}” added at the end of the bar.",
    ),
    (
        "Grupo borrado: lo que tenía dentro queda en su lugar.",
        "Group deleted: what it had inside stays in its place.",
    ),
    ("Borrado de la barra.", "Removed from the bar."),
    (
        "(vacío: arrastra algo aquí)",
        "(empty: drag something here)",
    ),
    ("Separador", "Separator"),
    ("Mostrarlo en la barra", "Show it in the bar"),
    (
        "⚙ Ajustes no se puede ocultar: es el camino de vuelta a este editor. Sí se puede meter \
         en un grupo.",
        "⚙ Settings cannot be hidden: it is the way back to this editor. It can be put into a \
         group, though.",
    ),
    (
        "de otra versión: se conserva, pero no se pinta",
        "from another version: kept, but not shown",
    ),
    ("acción", "action"),
    ("grupo · vacío", "group · empty"),
    ("grupo · 1 elemento", "group · 1 item"),
    ("grupo · {n} elementos", "group · {n} items"),
    ("(oculto)", "(hidden)"),
    (
        "Borrar el grupo (lo de dentro queda en su lugar)",
        "Delete the group (what is inside stays in its place)",
    ),
    ("Quitarlo de la barra", "Remove it from the bar"),
    (
        "Cambiar el nombre o el icono",
        "Change the name or the icon",
    ),
    ("⬆ Mover arriba", "⬆ Move up"),
    ("⬇ Mover abajo", "⬇ Move down"),
    ("Sacar del grupo", "Take out of the group"),
    ("Meter en", "Put into"),
    (
        "✏ Cambiar el nombre o el icono…",
        "✏ Change the name or the icon…",
    ),
    ("Icono", "Icon"),
    ("Sin icono", "No icon"),
    (
        "Un emoji o icono delante del nombre",
        "An emoji or icon before the name",
    ),
    (
        "Los botones de fábrica no se borran: quita su casilla para ocultarlos.",
        "Default buttons are not deleted: untick their checkbox to hide them.",
    ),
    (
        "Un grupo no puede ir dentro de sí mismo.",
        "A group cannot go inside itself.",
    ),
    (
        "Como mucho, {n} niveles de grupos.",
        "At most {n} levels of groups.",
    ),
    (
        "Como mucho, {n} elementos en la barra.",
        "At most {n} items in the bar.",
    ),
    (
        "La barra ha cambiado mientras tanto: vuelve a intentarlo.",
        "The bar has changed in the meantime: try again.",
    ),
];
