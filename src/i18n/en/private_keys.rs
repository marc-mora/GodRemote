//! (Véase `mod.rs`.) Claves privadas pegadas, conexiones temporales y
//! Wake-on-LAN.

pub(super) const T: super::Table = &[
    // --- Claves privadas pegadas ----------------------------------------
    ("En un fichero", "In a file"),
    ("Pegada en el baúl", "Pasted into the vault"),
    (
        "La clave es un fichero de este equipo",
        "The key is a file on this computer",
    ),
    (
        "El texto de la clave se guarda cifrado en el baúl, sin ningún fichero suelto en el disco",
        "The key's text is stored encrypted in the vault, with no loose file on disk",
    ),
    ("🔑 Pegar una clave…", "🔑 Paste a key…"),
    ("🔑 Pegar una clave privada…", "🔑 Paste a private key…"),
    (
        "Pega el texto de una clave privada (OpenSSH, PEM o PuTTY) en vez de dar un fichero",
        "Paste the text of a private key (OpenSSH, PEM or PuTTY) instead of giving a file",
    ),
    (
        "Guarda en el baúl el texto de una clave privada, sin dejar ningún fichero suelto: la \
         eliges en la ficha de los equipos («Clave privada ➡ Pegada en el baúl»)",
        "Stores the text of a private key in the vault, leaving no loose file: you pick it in the \
         hosts' details (\"Private key ➡ Pasted into the vault\")",
    ),
    (
        "También puedes pegar aquí una clave privada y elegirla en varios equipos.",
        "You can also paste a private key here and pick it on several hosts.",
    ),
    ("Nombre de la clave", "Key name"),
    ("p. ej. clave de producción", "e.g. production key"),
    (
        "pega aquí el texto de la clave (-----BEGIN …)",
        "paste the key's text here (-----BEGIN …)",
    ),
    (
        "OpenSSH, PEM o PuTTY (.ppk).",
        "OpenSSH, PEM or PuTTY (.ppk).",
    ),
    (
        "OpenSSH, PEM o PuTTY (.ppk). Se guarda cifrada en el baúl: no se deja ningún fichero.",
        "OpenSSH, PEM or PuTTY (.ppk). It is stored encrypted in the vault: no file is left \
         behind.",
    ),
    ("si la clave está cifrada", "if the key is encrypted"),
    ("Usar esta clave", "Use this key"),
    ("Ponle un nombre a la clave", "Give the key a name"),
    ("Olvidar la clave pegada", "Forget the pasted key"),
    (
        "Se guardará en el baúl al guardar la ficha.",
        "It will be stored in the vault when you save these details.",
    ),
    (
        "Baúl bloqueado: no se podrá guardar (sí sirve para una conexión temporal).",
        "Vault locked: it cannot be stored (it does work for a temporary connection).",
    ),
    (
        "Baúl bloqueado: la clave pegada no se puede guardar",
        "Vault locked: the pasted key cannot be stored",
    ),
    (
        "Baúl bloqueado: desbloquéalo para ver o elegir la clave guardada.",
        "Vault locked: unlock it to see or pick the stored key.",
    ),
    (
        "No hay ninguna clave pegada en el baúl todavía",
        "There is no pasted key in the vault yet",
    ),
    ("(clave borrada: elige otra)", "(key deleted: pick another)"),
    (
        "Su passphrase también está en el baúl.",
        "Its passphrase is in the vault too.",
    ),
    ("Sin passphrase guardada.", "No passphrase stored."),
    (
        "Clave privada guardada en el baúl",
        "Private key stored in the vault",
    ),
    ("{name} (clave privada)", "{name} (private key)"),
    ("clave privada: {what}", "private key: {what}"),
    ("sin passphrase", "no passphrase"),
    ("Copiar la clave", "Copy the key"),
    (
        "El texto de la clave privada, tal como se pegó",
        "The private key's text, just as it was pasted",
    ),
    (
        "Renombrar, cambiar la clave o su passphrase",
        "Rename, change the key or its passphrase",
    ),
    (
        "vacío: se queda la clave que ya tiene",
        "empty: it keeps the key it has",
    ),
    (
        "La clave ya no tiene passphrase: olvidar la guardada",
        "The key no longer has a passphrase: forget the stored one",
    ),
    (
        "Esta credencial no guarda una clave privada",
        "This credential holds no private key",
    ),
    (
        "Indica la ruta de la clave privada o pega la clave",
        "Give the path of the private key or paste the key",
    ),
    (
        "Elige la clave pegada del baúl",
        "Pick the pasted key from the vault",
    ),
    (
        "clave privada pegada en el baúl",
        "private key pasted into the vault",
    ),
    ("pegada en el baúl", "pasted into the vault"),
    (
        "Clave privada: pegada en el baúl",
        "Private key: pasted into the vault",
    ),
    (
        "Clave privada: pegada en el baúl, en la credencial «{name}»",
        "Private key: pasted into the vault, in the credential \"{name}\"",
    ),
    (
        "Clave privada: pegada en la ficha (conexión temporal)",
        "Private key: pasted into the details (temporary connection)",
    ),
    // --- Comprobación de una clave pegada -------------------------------
    (
        "Pega el texto de la clave privada",
        "Paste the private key's text",
    ),
    (
        "El texto es demasiado largo para una clave privada (más de {max} KiB)",
        "The text is too long for a private key (over {max} KiB)",
    ),
    (
        "Eso no es una clave privada: debe empezar por «-----BEGIN …PRIVATE KEY-----» o \
         «PuTTY-User-Key-File-»",
        "That is not a private key: it must start with \"-----BEGIN …PRIVATE KEY-----\" or \
         \"PuTTY-User-Key-File-\"",
    ),
    (
        "El texto parece una clave {format} pero no se puede leer: ¿está completo?",
        "The text looks like a {format} key but cannot be read: is it complete?",
    ),
    (
        "Es la referencia a una llave de seguridad FIDO2: no se puede pegar, se usa con el agente \
         SSH",
        "It is a reference to a FIDO2 security key: it cannot be pasted, it is used with the SSH \
         agent",
    ),
    (
        "La clave está cifrada: escribe su passphrase",
        "The key is encrypted: type its passphrase",
    ),
    (
        "La passphrase no abre esta clave",
        "The passphrase does not open this key",
    ),
    (
        "{algorithm}, cifrada ({format})",
        "{algorithm}, encrypted ({format})",
    ),
    (
        "{algorithm}, sin passphrase ({format})",
        "{algorithm}, no passphrase ({format})",
    ),
    // --- Conexiones temporales ------------------------------------------
    ("Conexión temporal", "Temporary connection"),
    (
        "Conexión temporal (no se guarda)…",
        "Temporary connection (not saved)…",
    ),
    (
        "⌛ Conexión temporal (no se guarda)…",
        "⌛ Temporary connection (not saved)…",
    ),
    (
        "conecta sin añadir nada al árbol",
        "connects without adding anything to the tree",
    ),
    (
        "Una ficha con todo lo de un equipo (autenticación, saltos, túneles…) que conecta sin \
         añadir nada al árbol",
        "Details with everything a host has (authentication, jump hosts, tunnels…) that connects \
         without adding anything to the tree",
    ),
    ("⏳ No se guarda en ningún sitio", "⏳ Not saved anywhere"),
    (
        "(ni en el árbol, ni en los recientes)",
        "(not in the tree, not in the recent list)",
    ),
    (
        "La conexión vale mientras su pestaña esté abierta: al cerrarla no queda nada, ni se \
         reabre al arrancar. Lo que escribas como contraseña se olvida al cerrarla",
        "The connection lasts while its tab is open: when you close it nothing is left, and it is \
         not reopened at startup. Any password you type is forgotten when you close it",
    ),
    (
        "Conexión temporal: no está en el árbol y no deja rastro al cerrarla",
        "Temporary connection: it is not in the tree and leaves no trace when closed",
    ),
    (
        "Abre la pestaña sin añadir el equipo al árbol",
        "Opens the tab without adding the host to the tree",
    ),
    ("Guardar en el árbol…", "Save to the tree…"),
    (
        "Si al final resulta útil: pide carpeta y nombre y pasa a ser un equipo como los demás",
        "If it turns out to be useful: it asks for a folder and a name and becomes a host like \
         any other",
    ),
    (
        "Guardar esta conexión en el árbol",
        "Save this connection to the tree",
    ),
    (
        "Al guardarla, la contraseña o la clave pegada que hayas escrito pasan al baúl.",
        "When you save it, the password or pasted key you typed goes into the vault.",
    ),
    (
        "Vale solo para esta conexión: se olvida al cerrar la pestaña.",
        "It only works for this connection: it is forgotten when the tab is closed.",
    ),
    ("Volver", "Back"),
    (
        "«{name}» guardado en el árbol",
        "\"{name}\" saved to the tree",
    ),
    // --- Wake-on-LAN ----------------------------------------------------
    ("Encendido (Wake-on-LAN)", "Power on (Wake-on-LAN)"),
    (
        "Encendido (Wake-on-LAN): {mac}",
        "Power on (Wake-on-LAN): {mac}",
    ),
    ("💡 Encender (Wake-on-LAN)", "💡 Power on (Wake-on-LAN)"),
    (
        "Con la dirección MAC del equipo, su menú del árbol ofrece «💡 Encender (Wake-on-LAN)»: \
         manda el paquete mágico a la difusión de la red local. El equipo tiene que admitirlo y \
         tenerlo activado en su BIOS.",
        "With the host's MAC address, its tree menu offers \"💡 Power on (Wake-on-LAN)\": it \
         sends the magic packet to the local network's broadcast address. The host has to support \
         it and have it enabled in its BIOS.",
    ),
    ("Dirección MAC", "MAC address"),
    (
        "opcional, p. ej. 00:11:22:33:44:55",
        "optional, e.g. 00:11:22:33:44:55",
    ),
    ("Dirección de destino", "Destination address"),
    (
        "Vacío: la difusión general de la red local. Solo se admiten direcciones de difusión o de \
         la red local",
        "Empty: the local network's general broadcast address. Only broadcast or local network \
         addresses are allowed",
    ),
    ("0: el de fábrica ({port})", "0: the default one ({port})"),
    ("Se mandará a {target}", "It will be sent to {target}"),
    (
        "No hay respuesta: que el paquete salga no quiere decir que el equipo arranque.",
        "There is no answer: the packet going out does not mean the host will start up.",
    ),
    (
        "Manda el paquete mágico a la difusión de la red local. No hay respuesta: solo se puede \
         decir que se ha enviado",
        "Sends the magic packet to the local network's broadcast address. There is no answer: all \
         that can be said is that it was sent",
    ),
    (
        "Hace falta la dirección MAC del equipo: ponla en su ficha, en «Encendido (Wake-on-LAN)»",
        "The host's MAC address is needed: set it in its details, under \"Power on \
         (Wake-on-LAN)\"",
    ),
    (
        "«{name}» no tiene dirección MAC: ponla en su ficha, en «Encendido (Wake-on-LAN)»",
        "\"{name}\" has no MAC address: set it in its details, under \"Power on (Wake-on-LAN)\"",
    ),
    (
        "Paquete de encendido enviado a {target} para {name} (no hay respuesta: no se sabe si \
         arrancará)",
        "Power-on packet sent to {target} for {name} (there is no answer: whether it starts up is \
         unknown)",
    ),
    (
        "No se pudo mandar el paquete de encendido: {error}",
        "The power-on packet could not be sent: {error}",
    ),
    (
        "{name} ya contesta en el puerto {port}",
        "{name} now answers on port {port}",
    ),
    (
        "{name} sigue sin contestar en el puerto {port} tres minutos después del paquete de \
         encendido",
        "{name} still does not answer on port {port} three minutes after the power-on packet",
    ),
    ("encendido (Wake-on-LAN)", "power on (Wake-on-LAN)"),
    (
        "La dirección MAC no es válida: son seis bytes en hexadecimal, como 00:11:22:33:44:55",
        "The MAC address is not valid: it is six bytes in hexadecimal, like 00:11:22:33:44:55",
    ),
    (
        "Esa dirección MAC no es de ningún equipo",
        "That MAC address belongs to no host",
    ),
    (
        "Wake-on-LAN: indica la dirección MAC",
        "Wake-on-LAN: give the MAC address",
    ),
    (
        "Wake-on-LAN: el puerto no es válido",
        "Wake-on-LAN: the port is not valid",
    ),
    (
        "No se sabe a qué dirección corresponde «{host}»",
        "Which address \"{host}\" stands for is unknown",
    ),
    (
        "El paquete de Wake-on-LAN solo viaja por IPv4: indica una dirección IPv4 de difusión",
        "The Wake-on-LAN packet only travels over IPv4: give an IPv4 broadcast address",
    ),
    (
        "«{host}» no es una dirección de difusión ni de la red local: a una dirección de Internet \
         no se manda nada",
        "\"{host}\" is neither a broadcast nor a local network address: nothing is sent to an \
         address on the Internet",
    ),
    (
        "No se pudo abrir el socket UDP: {e}",
        "The UDP socket could not be opened: {e}",
    ),
    (
        "Esta máquina no deja mandar a la difusión: {e}",
        "This computer does not allow sending to the broadcast address: {e}",
    ),
    (
        "No se pudo enviar el paquete: {e}",
        "The packet could not be sent: {e}",
    ),
    (
        "El paquete se ha enviado a medias",
        "The packet was only partly sent",
    ),
];
