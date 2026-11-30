//! (Véase `mod.rs`.) Baúl: reutilizar contraseñas guardadas de otros equipos.

pub(super) const T: super::Table = &[
    // --- credentials/reuse.rs ----------------------------------------------
    ("Contraseña", "Password"),
    (
        "Eso no es la contraseña de un equipo o de una carpeta",
        "That is not the password of a host or a folder",
    ),
    (
        "Esa contraseña ya no está en el baúl o su equipo ya no la usa",
        "That password is no longer in the vault or its host no longer uses it",
    ),
    (
        "Es de una carpeta compartida o de inventario, que no se puede cambiar: solo se puede \
         copiar su contraseña",
        "It belongs to a shared or inventory folder, which cannot be changed: its password \
         can only be copied",
    ),
    (
        "Esa contraseña ya no está en el baúl",
        "That password is no longer in the vault",
    ),
    (
        "No se pudo guardar el árbol de equipos",
        "Could not save the host tree",
    ),
    // --- El selector de la ficha (ui/credentials_view/reuse.rs) -------------
    ("carpeta", "folder"),
    ("carpeta; la hereda 1 equipo", "folder; 1 host inherits it"),
    (
        "carpeta; la heredan {n} equipos",
        "folder; {n} hosts inherit it",
    ),
    ("{what} · passphrase de la clave", "{what} · key passphrase"),
    ("passphrase de la clave", "key passphrase"),
    ("Contraseña de «{name}»", "Password of \"{name}\""),
    ("Passphrase de «{name}»", "Passphrase of \"{name}\""),
    (
        "Contraseña de la carpeta «{name}»",
        "Password of the folder \"{name}\"",
    ),
    (
        "Passphrase de la carpeta «{name}»",
        "Passphrase of the folder \"{name}\"",
    ),
    ("Nombre de la credencial", "Credential name"),
    ("Usuario", "User"),
    ("opcional", "optional"),
    ("🔍 Buscar…", "🔍 Search…"),
    (
        "No hay credenciales: créalas en 🔐 Baúl ➡ Ver lo guardado…, o guarda aquí la de un \
         equipo",
        "There are no credentials: create them in 🔐 Vault ➡ View stored secrets…, or save a \
         host's one here",
    ),
    ("Credenciales con nombre", "Named credentials"),
    ("Ninguna todavía", "None yet"),
    ("Guardadas en otros equipos", "Saved for other hosts"),
    (
        "Contraseñas que ya guardaste en el baúl para otros equipos o carpetas. Al elegir una \
         puedes convertirla en una credencial con nombre que usen los dos, o copiarla",
        "Passwords you already saved in the vault for other hosts or folders. When you choose \
         one, you can turn it into a named credential that both use, or copy it",
    ),
    (
        "Nada coincide con «{filter}»",
        "Nothing matches \"{filter}\"",
    ),
    (
        "Pasa a ser una credencial con nombre que usarán esta ficha y la carpeta «{name}» (con \
         los equipos que heredan de ella): cambiarla después la cambia en todos.",
        "It becomes a named credential used by this form and the folder \"{name}\" (with the \
         hosts that inherit from it): changing it later changes it for all of them.",
    ),
    (
        "Pasa a ser una credencial con nombre que usarán esta ficha y «{name}»: cambiarla \
         después la cambia en los dos.",
        "It becomes a named credential used by this form and \"{name}\": changing it later \
         changes it for both.",
    ),
    (
        "Convertir en credencial compartida",
        "Turn into a shared credential",
    ),
    (
        "Crea la credencial ahora, con este nombre, y el otro equipo pasa a usarla (su copia \
         propia se borra del baúl)",
        "Creates the credential now, with this name, and the other host starts using it (its \
         own copy is deleted from the vault)",
    ),
    ("Copiar solo la contraseña", "Copy the password only"),
    (
        "Esta ficha guarda su propia copia, independiente: cambiar una no cambia la otra",
        "This form keeps its own, independent copy: changing one does not change the other",
    ),
    ("Cancelar", "Cancel"),
    (
        "Baúl bloqueado: desbloquéalo para ver o elegir la credencial.",
        "Vault locked: unlock it to see or choose the credential.",
    ),
    (
        "Credencial «{name}» creada: ya la usa «{origin}», y esta ficha la usará al guardarla.",
        "Credential \"{name}\" created: \"{origin}\" already uses it, and this form will use it \
         once saved.",
    ),
    (
        "«{origin}» ya usaba la credencial «{name}»: esta ficha la usará al guardarla.",
        "\"{origin}\" already used the credential \"{name}\": this form will use it once saved.",
    ),
    (
        "Copiada la de «{origin}»: esta ficha la guardará como suya (independiente) al \
         guardarla.",
        "Copied from \"{origin}\": this form will save it as its own (independent) once saved.",
    ),
    (
        "No se pudo borrar del baúl su copia antigua, que ya no se usa: se puede borrar en 🔐 \
         Baúl ➡ Ver lo guardado…",
        "Could not delete its old copy, no longer used, from the vault: it can be deleted in 🔐 \
         Vault ➡ View stored secrets…",
    ),
    // --- El visor del baúl --------------------------------------------------
    ("Convertir en credencial…", "Turn into a credential…"),
    (
        "La convierte en una credencial con nombre que este equipo usa y que puedes elegir en \
         otros: cambiarla después la cambia en todos",
        "Turns it into a named credential that this host uses and that you can choose on \
         others: changing it later changes it for all of them",
    ),
    (
        "Convertir en credencial: {what}",
        "Turn into a credential: {what}",
    ),
    (
        "«{name}» pasará a usar la credencial y su copia propia se borrará; podrás elegirla en \
         otros equipos, y cambiarla después la cambiará en todos.",
        "\"{name}\" will use the credential and its own copy will be deleted; you will be able \
         to choose it on other hosts, and changing it later will change it for all of them.",
    ),
    ("Convertir", "Convert"),
    (
        "Credencial «{name}» creada: la usa «{origin}», y ya puedes elegirla en otros equipos.",
        "Credential \"{name}\" created: \"{origin}\" uses it, and you can now choose it on other \
         hosts.",
    ),
];
