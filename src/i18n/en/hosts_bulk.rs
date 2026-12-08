//! (Véase `mod.rs`.) Crear equipos de una lista y copiarlos como orden ssh.

pub(super) const T: super::Table = &[
    // --- src/ui/hosts_bulk.rs: la ventana ---
    (
        "➕ Crear varios de una lista…",
        "➕ Create several from a list…",
    ),
    (
        "Pega una lista de equipos (uno por línea o un CSV) y se crean todos de golpe, con una \
         vista previa antes",
        "Paste a list of hosts (one per line or a CSV) and they are all created at once, with a \
         preview first",
    ),
    (
        "Crear varios equipos de una lista",
        "Create several hosts from a list",
    ),
    (
        "Un equipo por línea: usuario@host:puerto, un host a secas, una orden ssh entera o un CSV \
         con cabecera. Las líneas vacías y las que empiezan por # se saltan.",
        "One host per line: user@host:port, a bare host, a whole ssh command or a CSV with a \
         header. Empty lines and lines starting with # are skipped.",
    ),
    (
        "ana@web-01, ana@web-02:2222, un host por línea…",
        "ana@web-01, ana@web-02:2222, one host per line…",
    ),
    (
        "para las líneas que no lo traigan",
        "for the lines that do not bring one",
    ),
    ("Repetidos", "Repeated"),
    ("Saltarlos", "Skip them"),
    ("Crearlos igual", "Create them anyway"),
    ("Color para sus pestañas", "Color for their tabs"),
    ("➕ Crear {n} equipo(s)", "➕ Create {n} host(s)"),
    (
        "Pega una lista y marca lo que quieras crear",
        "Paste a list and tick what you want to create",
    ),
    ("{n} línea(s) sin entender", "{n} line(s) not understood"),
    ("(pega la lista arriba)", "(paste the list above)"),
    (
        "{n} línea(s); nada se crea hasta pulsar el botón",
        "{n} line(s); nothing is created until you press the button",
    ),
    ("{n} repetido(s)", "{n} repeated"),
    (
        "Quitar esta línea de la lista",
        "Remove this line from the list",
    ),
    ("No se crea nada", "Nothing is created"),
    ("{n} equipo(s) creados", "{n} host(s) created"),
    // --- src/ui/hosts_bulk.rs: lo que se lee de la lista ---
    (
        "Solo se han leído las primeras {max} líneas de la lista.",
        "Only the first {max} lines of the list were read.",
    ),
    (
        "Una lista trae {max} equipos como mucho: el resto se ha dejado fuera.",
        "A list holds {max} hosts at most: the rest were left out.",
    ),
    (
        "Alguna línea era larguísima: solo se han leído sus primeros {max} caracteres.",
        "Some line was extremely long: only its first {max} characters were read.",
    ),
    (
        "No se usan estas columnas de la cabecera: {columnas}.",
        "These header columns are not used: {columnas}.",
    ),
    (
        "Alguna línea trae más columnas que la cabecera: las de más se pasan por alto.",
        "Some line has more columns than the header: the extra ones are ignored.",
    ),
    (
        "El CSV no trae cabecera: se entiende nombre, host, usuario, puerto, etiquetas.",
        "The CSV has no header: name, host, user, port, tags is assumed.",
    ),
    (
        "Repetido: lo mismo que la línea {linea}",
        "Repeated: the same as line {linea}",
    ),
    (
        "Ya está en el árbol: «{equipo}»",
        "Already in the tree: “{equipo}”",
    ),
    (
        "La línea no dice a qué equipo conectar",
        "The line does not say which host to connect to",
    ),
    (
        "No se entiende el protocolo «{protocolo}»: se usa el de la ventana",
        "Protocol “{protocolo}” is not understood: the one in the window is used",
    ),
    (
        "«{equipo}» no parece un equipo: no se crea",
        "“{equipo}” does not look like a host: it is not created",
    ),
    (
        "«{usuario}» no parece un usuario: no se crea",
        "“{usuario}” does not look like a user: it is not created",
    ),
    (
        "El usuario del host («{destino}») manda sobre el de la columna («{columna}»)",
        "The user in the host (“{destino}”) wins over the one in the column (“{columna}”)",
    ),
    (
        "La línea trae dos puertos: se usa el de la columna ({puerto})",
        "The line brings two ports: the one in the column is used ({puerto})",
    ),
    // --- src/ui/hosts_bulk.rs y src/ui/util.rs: copiar como orden ssh ---
    ("📋 Copiar como orden ssh", "📋 Copy as ssh command"),
    (
        "Deja en el portapapeles la orden que lleva a este equipo. Nunca la contraseña ni nada \
         del baúl",
        "Puts the command that leads to this host on the clipboard. Never the password or \
         anything from the vault",
    ),
    (
        "Copiado al portapapeles: {orden}",
        "Copied to the clipboard: {orden}",
    ),
    (
        "Un equipo de {protocolo} no se puede escribir como una orden ssh: solo los de SSH y SFTP",
        "A {protocolo} host cannot be written as an ssh command: only SSH and SFTP ones",
    ),
    (
        "El equipo no tiene host: no hay orden que escribir",
        "The host has no address: there is no command to write",
    ),
    (
        "Al volver a pegarla, de los saltos encadenados solo se recupera el primero.",
        "When pasted back, only the first of the chained jump hosts is recovered.",
    ),
    (
        "Los saltos no van en la orden: {motivo}",
        "The jump hosts are not in the command: {motivo}",
    ),
    (
        "La orden no lleva la contraseña: se pide al conectar.",
        "The command does not carry the password: it is asked for when connecting.",
    ),
    (
        "Nada de lo guardado (baúl, KeePass, Bitwarden) va en la orden.",
        "Nothing stored (vault, KeePass, Bitwarden) goes in the command.",
    ),
    (
        "Su clave privada está pegada en el baúl, no en un fichero: la orden no la lleva.",
        "Its private key is pasted in the vault, not in a file: the command does not carry it.",
    ),
    (
        "Se conectará con las claves del agente SSH, como hace la orden.",
        "It will connect with the keys in the SSH agent, just like the command.",
    ),
    (
        "Las órdenes que se envían al conectar no van en la orden.",
        "The commands sent on connecting are not in the command.",
    ),
    (
        "Es un equipo de SFTP: la orden abre un terminal SSH al mismo sitio.",
        "This is an SFTP host: the command opens an SSH terminal to the same place.",
    ),
    (
        "Este equipo sale por el proxy de los ajustes; la orden conecta directamente.",
        "This host goes out through the proxy in the settings; the command connects directly.",
    ),
];
