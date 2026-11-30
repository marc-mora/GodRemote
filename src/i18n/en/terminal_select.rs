//! (Véase `mod.rs`.) Terminal: seleccionar con desplazamiento, tecla Opción de macOS y SFTP desde la pestaña.

pub(super) const T: super::Table = &[
    // La tecla Opción de macOS.
    ("Tecla Opción (macOS)", "Option key (macOS)"),
    (
        "Escribe caracteres (@, #, €…)",
        "Types characters (@, #, €…)",
    ),
    ("Funciona como Meta (Esc+tecla)", "Works as Meta (Esc+key)"),
    (
        "«Escribe caracteres»: Opción+tecla escribe lo que da la distribución del teclado (en \
         un Mac español, Opción+2 es @ y Opción+1 es |), como Terminal.app e iTerm2; los \
         atajos con Alt no actúan con esas teclas. «Funciona como Meta»: Opción+tecla envía \
         Esc y la tecla (Opción+b es Esc b), para los atajos de bash y emacs. Es de este \
         equipo: no se sincroniza.",
        "\"Types characters\": Option+key types what the keyboard layout gives (on a Spanish \
         Mac, Option+2 is @ and Option+1 is |), like Terminal.app and iTerm2; shortcuts with \
         Alt don't act on those keys. \"Works as Meta\": Option+key sends Esc and the key \
         (Option+b is Esc b), for bash and emacs shortcuts. It belongs to this computer: it \
         is not synced.",
    ),
    (
        "En macOS, {shortcut} escribe un carácter (@, #, €…): no actuará como atajo \
         mientras el ajuste «Tecla Opción (macOS)» sea «Escribe caracteres».",
        "On macOS, {shortcut} types a character (@, #, €…): it won't act as a shortcut \
         while the \"Option key (macOS)\" setting is \"Types characters\".",
    ),
    // «Abrir SFTP» en el menú del terminal y en el de la pestaña.
    ("📂 Abrir SFTP", "📂 Open SFTP"),
    (
        "Explorar ficheros sobre esta misma conexión",
        "Browse files over this same connection",
    ),
];
