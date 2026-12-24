//! (Véase `mod.rs`.) Las reglas de resaltado: colores, clases de regla, lo
//! que les pasa a las expresiones y su apartado de los ajustes.

pub(super) const T: super::Table = &[
    // --- src/highlight.rs ---
    ("Naranja", "Orange"),
    ("Rosa", "Pink"),
    ("Turquesa", "Teal"),
    ("Violeta", "Violet"),
    ("Lima", "Lime"),
    ("Azul vivo", "Bright blue"),
    ("Ocre", "Ochre"),
    ("Fucsia", "Fuchsia"),
    // --- src/highlight/expr.rs ---
    (
        "Es demasiado grande: acorta las repeticiones, como {1,500}.",
        "It is too big: shorten the repetitions, such as {1,500}.",
    ),
    (
        "Es demasiado larga: caben 500 caracteres.",
        "It is too long: the limit is 500 characters.",
    ),
    ("No está bien escrita.", "It is not well formed."),
    (
        "Falta cerrar un paréntesis.",
        "A parenthesis is not closed.",
    ),
    (
        "Sobra un paréntesis de cierre.",
        "There is an extra closing parenthesis.",
    ),
    (
        "Falta cerrar un corchete.",
        "A square bracket is not closed.",
    ),
    (
        "Un *, un + o un ? no tiene delante nada que repetir.",
        "A *, a + or a ? has nothing before it to repeat.",
    ),
    (
        "En una repetición como {1,3}, el primer número tiene que ser el menor.",
        "In a repetition such as {1,3}, the first number must be the smaller one.",
    ),
    (
        "Una repetición entre llaves tiene que ser como {3}, {3,} o {1,3}.",
        "A repetition in braces must look like {3}, {3,} or {1,3}.",
    ),
    (
        "En un rango como [a-z], la primera letra tiene que ir antes que la segunda.",
        "In a range such as [a-z], the first letter must come before the second.",
    ),
    (
        "No se admiten (?=…), (?!…), (?<=…) ni (?<!…).",
        "(?=…), (?!…), (?<=…) and (?<!…) are not supported.",
    ),
    (
        "No se admiten las referencias a un paréntesis anterior, como \\1.",
        "References to an earlier parenthesis, such as \\1, are not supported.",
    ),
    (
        "No se admiten las clases de letras de Unicode, como \\p{L}.",
        "Unicode letter classes, such as \\p{L}, are not supported.",
    ),
    (
        "Detrás de una barra (\\) hay algo que no se entiende.",
        "There is something after a backslash (\\) that makes no sense.",
    ),
    // --- src/ui/highlight_view.rs ---
    ("Palabras", "Words"),
    ("Direcciones IP", "IP addresses"),
    ("Direcciones MAC", "MAC addresses"),
    ("Expresión regular", "Regular expression"),
    ("expresión regular", "regular expression"),
    ("IPv4 e IPv6", "IPv4 and IPv6"),
    ("Solo IPv4", "IPv4 only"),
    ("Solo IPv6", "IPv6 only"),
    ("Plantillas", "Templates"),
    ("Dirección IPv4", "IPv4 address"),
    ("Dirección MAC", "MAC address"),
    ("Identificador UUID", "UUID"),
    ("Fecha y hora", "Date and time"),
    (
        "Caben {n} reglas como mucho",
        "There is room for {n} rules at most",
    ),
    (
        "Si dos reglas chocan, gana la que va antes.",
        "If two rules clash, the earlier one wins.",
    ),
    ("Elegir el color", "Choose the color"),
    (
        "Este color apenas se distingue del fondo del terminal",
        "This color barely stands out from the terminal background",
    ),
    ("Del tema: cambian con él", "From the theme: they follow it"),
    (
        "Fijos: iguales en todos los temas",
        "Fixed: the same in every theme",
    ),
    ("O el que quieras", "Or any other you like"),
    ("Código", "Code"),
    (
        "Apagada: tardaba demasiado y frenaba la pantalla.",
        "Turned off: it took too long and slowed the window down.",
    ),
    ("Volver a probar", "Try again"),
    (
        "escribe o pega una línea del terminal",
        "type or paste a line from the terminal",
    ),
    (
        "Con el modo presentación puesto, las direcciones IP y MAC no se pintan.",
        "While presentation mode is on, IP and MAC addresses are not colored.",
    ),
    (
        "Volver a las reglas de fábrica",
        "Back to the factory rules",
    ),
    (
        "Se borran las reglas que tienes y vuelven las de errores, avisos y aciertos. No se puede deshacer.",
        "Your rules are deleted and the ones for errors, warnings and successes come back. This cannot be undone.",
    ),
    // --- src/ui/settings_view/sections.rs ---
    (
        "Resaltar con su color lo que digan estas reglas",
        "Highlight what these rules say, each in its color",
    ),
    (
        "No distingue mayúsculas y respeta lo que el servidor ya haya coloreado. Las palabras se pintan solo si están enteras",
        "It ignores case and leaves alone what the server has already colored. Words are only painted when they are whole",
    ),
];
