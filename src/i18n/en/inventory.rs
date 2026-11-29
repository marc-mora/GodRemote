//! Carpetas de inventario: Ansible, nubes y Proxmox.
//! (Véase `mod.rs`.)

pub(super) const T: super::Table = &[
    // --- Fuentes y definición -------------------------------------------
    ("Inventario de Ansible", "Ansible inventory"),
    ("Proxmox (por SSH)", "Proxmox (over SSH)"),
    ("inventario", "inventory"),
    // --- Errores de una fuente ------------------------------------------
    (
        "«{tool}» no está instalado en este equipo",
        "“{tool}” is not installed on this computer",
    ),
    (
        "La sesión de «{tool}» ha caducado o no se ha iniciado en este equipo",
        "The “{tool}” session has expired or was never started on this computer",
    ),
    (
        "«{tool}» no ha terminado a tiempo",
        "“{tool}” did not finish in time",
    ),
    (
        "«{tool}» ha devuelto demasiado",
        "“{tool}” returned too much",
    ),
    (
        "No se entiende lo que devuelve «{tool}»",
        "What “{tool}” returns cannot be understood",
    ),
    (
        "«{tool}» ha terminado con error (código {code})",
        "“{tool}” ended with an error (code {code})",
    ),
    ("«{tool}» ha fallado", "“{tool}” failed"),
    (
        "No se ha podido leer la fuente",
        "The source could not be read",
    ),
    (
        "No se ha podido conectar con el nodo Proxmox",
        "Could not connect to the Proxmox node",
    ),
    (
        "Instala la AWS CLI e inicia sesión con «aws configure» o «aws sso login».",
        "Install the AWS CLI and sign in with “aws configure” or “aws sso login”.",
    ),
    (
        "Instala la CLI de Azure e inicia sesión con «az login».",
        "Install the Azure CLI and sign in with “az login”.",
    ),
    (
        "Instala el SDK de Google Cloud e inicia sesión con «gcloud auth login».",
        "Install the Google Cloud SDK and sign in with “gcloud auth login”.",
    ),
    (
        "Para un directorio o un inventario dinámico hace falta Ansible (ansible-inventory) \
         instalado; un fichero INI o YAML se lee sin él.",
        "A directory or a dynamic inventory needs Ansible (ansible-inventory) installed; an INI \
         or YAML file is read without it.",
    ),
    (
        "Ejecuta «aws sso login» (o «aws configure») en un terminal y pulsa «Actualizar ahora».",
        "Run “aws sso login” (or “aws configure”) in a terminal and press “Update now”.",
    ),
    (
        "Ejecuta «az login» en un terminal y pulsa «Actualizar ahora».",
        "Run “az login” in a terminal and press “Update now”.",
    ),
    (
        "Ejecuta «gcloud auth login» en un terminal y pulsa «Actualizar ahora».",
        "Run “gcloud auth login” in a terminal and press “Update now”.",
    ),
    ("Orden: {command}", "Command: {command}"),
    (
        "Las carpetas de Proxmox se actualizan por SSH desde la aplicación",
        "Proxmox folders are updated over SSH from the application",
    ),
    (
        "La actualización se ha interrumpido",
        "The update was interrupted",
    ),
    (
        "Elige el nodo Proxmox: un equipo SSH del árbol",
        "Choose the Proxmox node: an SSH host from the tree",
    ),
    ("ha devuelto demasiado", "it returned too much"),
    // --- Nubes ----------------------------------------------------------
    (
        "Valor no válido para {what}: «{value}»",
        "Invalid value for {what}: “{value}”",
    ),
    ("el perfil", "the profile"),
    ("la región", "the region"),
    ("la suscripción", "the subscription"),
    ("el grupo de recursos", "the resource group"),
    ("el proyecto", "the project"),
    ("No es una nube", "It is not a cloud"),
    ("falta «Reservations»", "“Reservations” is missing"),
    (
        "se esperaba una lista de máquinas",
        "a list of machines was expected",
    ),
    // --- Inventarios de Ansible -----------------------------------------
    (
        "Indica el fichero o el directorio del inventario",
        "Enter the inventory file or directory",
    ),
    (
        "{path} no existe en este equipo",
        "{path} does not exist on this computer",
    ),
    (
        "{path} no es un fichero de texto",
        "{path} is not a text file",
    ),
    ("tiene más de {max} grupos", "it has more than {max} groups"),
    ("tiene más de {max} equipos", "it has more than {max} hosts"),
    (
        "«{pattern}» da más de {max} equipos",
        "“{pattern}” gives more than {max} hosts",
    ),
    (
        "paso no válido en «{pattern}»",
        "invalid step in “{pattern}”",
    ),
    (
        "el rango de «{pattern}» debe tener el principio y el final con las mismas cifras",
        "the range in “{pattern}” must have the same number of digits at its start and end",
    ),
    (
        "el rango de «{pattern}» va hacia atrás",
        "the range in “{pattern}” goes backwards",
    ),
    (
        "rango no válido en «{pattern}»",
        "invalid range in “{pattern}”",
    ),
    ("comillas sin cerrar", "unclosed quotes"),
    ("línea {n}: {error}", "line {n}: {error}"),
    ("sección sin cerrar", "unclosed section"),
    (
        "texto de más tras la sección",
        "extra text after the section",
    ),
    (
        "nombre de grupo no válido: «{name}»",
        "invalid group name: “{name}”",
    ),
    (
        "la sección [{name}:{other}] no es de ningún tipo conocido",
        "section [{name}:{other}] is not of any known type",
    ),
    (
        "se esperaba «variable=valor» y hay «{word}»",
        "“variable=value” was expected, but there is “{word}”",
    ),
    (
        "tiene demasiados niveles de grupos",
        "it has too many levels of groups",
    ),
    (
        "las variables del grupo «{name}» no son un mapa",
        "the variables of group “{name}” are not a mapping",
    ),
    (
        "los subgrupos del grupo «{name}» no son un mapa",
        "the subgroups of group “{name}” are not a mapping",
    ),
    (
        "los equipos del grupo «{name}» no son un mapa",
        "the hosts of group “{name}” are not a mapping",
    ),
    (
        "el grupo «{name}» no es un mapa",
        "group “{name}” is not a mapping",
    ),
    (
        "no es un inventario: debería empezar por los grupos",
        "it is not an inventory: it should start with the groups",
    ),
    (
        "no es la salida de ansible-inventory",
        "it is not the output of ansible-inventory",
    ),
    (
        "el grupo «all» no puede ser subgrupo de otro",
        "group “all” cannot be a subgroup of another one",
    ),
    (
        "los subgrupos de «{name}» forman un bucle",
        "the subgroups of “{name}” form a loop",
    ),
    // --- YAML -----------------------------------------------------------
    ("sangría con tabuladores", "indentation with tabs"),
    ("sangría inesperada", "unexpected indentation"),
    ("se esperaba «clave: valor»", "“key: value” was expected"),
    ("clave no válida", "invalid key"),
    ("demasiados valores", "too many values"),
    ("demasiados niveles", "too many levels"),
    ("alias sin su ancla", "alias without its anchor"),
    ("colección sin cerrar", "unclosed collection"),
    (
        "texto de más tras la colección",
        "extra text after the collection",
    ),
    ("lista sin cerrar", "unclosed list"),
    ("se esperaba «,» o «]»", "“,” or “]” was expected"),
    ("mapa sin cerrar", "unclosed mapping"),
    ("se esperaba «,» o «}»", "“,” or “}” was expected"),
    ("valor no válido", "invalid value"),
    // --- Carpetas compartidas y sincronización --------------------------
    (
        "«{name}» es una carpeta de inventario y no se publica: sus equipos salen de una fuente \
         de este equipo (Ansible, una nube o Proxmox) y cada compañero tendría que preguntar a \
         la suya. Crea en su lugar una carpeta de inventario igual en cada equipo.",
        "“{name}” is an inventory folder and is not published: its hosts come from a source on \
         this computer (Ansible, a cloud or Proxmox), and each colleague would have to ask their \
         own. Create an identical inventory folder on each computer instead.",
    ),
    (
        "{n} carpeta(s) de inventario se han dejado fuera: GodRemote no las publica",
        "{n} inventory folder(s) were left out: GodRemote does not publish them",
    ),
    (
        "{n} carpeta(s) de inventario no se publican: cada uno rellena las suyas con su propia \
         fuente",
        "{n} inventory folder(s) are not published: everyone fills theirs from their own source",
    ),
    // --- Trabajo de fondo y avisos --------------------------------------
    (
        "No se pudo guardar {file}: {e}",
        "Could not save {file}: {e}",
    ),
    ("hoy a las {time}", "today at {time}"),
    ("el {date} a las {time}", "on {date} at {time}"),
    (
        "{rescued} elemento(s) que estaban dentro de una carpeta de inventario han pasado a la \
         carpeta de arriba: sus equipos los manda la fuente",
        "{rescued} item(s) that were inside an inventory folder have moved to the folder above: \
         its hosts are set by the source",
    ),
    (
        "{equipos} ya no está(n) en la carpeta de inventario «{name}»: sus pestañas siguen \
         abiertas, pero no se volverán a abrir solas",
        "No longer in the inventory folder “{name}”: {equipos}. Their tabs stay open, but will \
         not be reopened automatically",
    ),
    (
        "{n} elemento(s) que estaban dentro de «{name}» han pasado a la carpeta de arriba: sus \
         equipos los manda la fuente",
        "{n} item(s) that were inside “{name}” have moved to the folder above: its hosts are set \
         by the source",
    ),
    (
        "Carpeta de inventario «{name}»: {n} equipo(s)",
        "Inventory folder “{name}”: {n} host(s)",
    ),
    (
        " ({nuevos} nuevos, {quitados} quitados)",
        " ({nuevos} new, {quitados} removed)",
    ),
    (
        "Carpeta de inventario «{name}»: {error}",
        "Inventory folder “{name}”: {error}",
    ),
    // --- Solo lectura ---------------------------------------------------
    (
        "Es de una carpeta de inventario: lo manda su fuente. Duplícalo para tener una copia tuya \
         que puedas cambiar.",
        "It belongs to an inventory folder: its source sets it. Duplicate it to get a copy of your \
         own that you can change.",
    ),
    (
        "Las carpetas de inventario no se reorganizan: sus equipos los manda la fuente",
        "Inventory folders cannot be rearranged: their hosts are set by the source",
    ),
    (
        "No se puede crear nada dentro de una carpeta de inventario",
        "Nothing can be created inside an inventory folder",
    ),
    (
        "Copia creada fuera de la carpeta de inventario: ya es tuya y la puedes cambiar",
        "Copy created outside the inventory folder: it is yours now and you can change it",
    ),
    (
        "No hay carpetas de inventario",
        "There are no inventory folders",
    ),
    // --- Barra, paleta y árbol ------------------------------------------
    ("🗄 De inventario…", "🗄 Inventory folder…"),
    (
        "Una carpeta cuyos equipos salen de Ansible, AWS, Azure, Google Cloud o Proxmox y se \
         actualizan solos",
        "A folder whose hosts come from Ansible, AWS, Azure, Google Cloud or Proxmox and update \
         themselves",
    ),
    ("Más tipos de carpeta", "More kinds of folder"),
    ("Nueva carpeta de inventario", "New inventory folder"),
    (
        "Ansible, AWS, Azure, Google Cloud o Proxmox",
        "Ansible, AWS, Azure, Google Cloud or Proxmox",
    ),
    (
        "Actualizar las carpetas de inventario",
        "Update the inventory folders",
    ),
    (
        "volver a preguntar a sus fuentes",
        "ask their sources again",
    ),
    ("Actualizar ahora", "Update now"),
    ("Actualizando…", "Updating…"),
    (
        "Actualizada {when} · {n} equipo(s)",
        "Updated {when} · {n} host(s)",
    ),
    ("Sin actualizar todavía", "Not updated yet"),
    (
        "Carpeta de inventario · {source}",
        "Inventory folder · {source}",
    ),
    ("Se actualiza a mano", "Updated by hand"),
    (
        "Se actualiza sola cada {n} minuto(s)",
        "Updates itself every {n} minute(s)",
    ),
    ("🗄 Fuente y actualización…", "🗄 Source and updates…"),
    (
        "De dónde salen sus equipos y cada cuánto se actualiza",
        "Where its hosts come from and how often it is updated",
    ),
    (
        "Su nombre y los valores para sus equipos: usuario, autenticación, saltos, color…",
        "Its name and the values for its hosts: user, authentication, jump hosts, color…",
    ),
    (
        "Grupo de la carpeta de inventario «{name}»",
        "Group of the inventory folder “{name}”",
    ),
    (
        "🗄 Nueva subcarpeta de inventario…",
        "🗄 New inventory subfolder…",
    ),
    ("🗄 Nueva carpeta de inventario…", "🗄 New inventory folder…"),
    (
        "Sus equipos salen de Ansible, AWS, Azure, Google Cloud o Proxmox y se actualizan solos",
        "Its hosts come from Ansible, AWS, Azure, Google Cloud or Proxmox and update themselves",
    ),
    (
        "🗄 De la carpeta de inventario «{name}»",
        "🗄 From the inventory folder “{name}”",
    ),
    (
        "La copia es tuya: va fuera de la carpeta de inventario y la puedes cambiar",
        "The copy is yours: it goes outside the inventory folder and you can change it",
    ),
    (
        "🔄 Actualizar la carpeta de inventario",
        "🔄 Update the inventory folder",
    ),
    (
        "No se edita, mueve ni borra: lo manda la fuente.",
        "It cannot be edited, moved or deleted: the source sets it.",
    ),
    (
        "De la carpeta de inventario «{name}»",
        "From the inventory folder “{name}”",
    ),
    (
        "Parada, según la fuente",
        "Stopped, according to the source",
    ),
    // --- Ventana --------------------------------------------------------
    ("Carpeta de inventario", "Inventory folder"),
    ("Guardada.", "Saved."),
    ("Crear y actualizar", "Create and update"),
    ("Valores para sus equipos…", "Values for its hosts…"),
    (
        "Usuario, autenticación, saltos, color… que se aplican a sus equipos, como en cualquier \
         carpeta",
        "User, authentication, jump hosts, color… applied to its hosts, as in any folder",
    ),
    ("p. ej. AWS producción", "e.g. AWS production"),
    ("Fuente", "Source"),
    ("Inventario", "Inventory"),
    (
        "fichero INI o YAML, o un directorio",
        "INI or YAML file, or a directory",
    ),
    ("Elegir un fichero", "Choose a file"),
    ("Elegir un directorio", "Choose a directory"),
    (
        "Leerlo con ansible-inventory (también group_vars y host_vars)",
        "Read it with ansible-inventory (also group_vars and host_vars)",
    ),
    ("Perfil", "Profile"),
    ("el de siempre", "the usual one"),
    ("Región", "Region"),
    (
        "la del perfil (p. ej. eu-west-1)",
        "the profile's (e.g. eu-west-1)",
    ),
    ("Suscripción", "Subscription"),
    ("la activa", "the active one"),
    ("Grupo de recursos", "Resource group"),
    ("todos", "all"),
    ("Proyecto", "Project"),
    ("el configurado", "the configured one"),
    ("Nodo Proxmox", "Proxmox node"),
    (
        "(elige un equipo SSH del árbol)",
        "(choose an SSH host from the tree)",
    ),
    (
        "No hay equipos SSH en el árbol",
        "There are no SSH hosts in the tree",
    ),
    (
        "Pedir su dirección al agente invitado de cada máquina",
        "Ask each machine's guest agent for its address",
    ),
    (
        "Si no lo tiene (o está apagada), su nombre hace de dirección",
        "If it has none (or is off), its name is used as the address",
    ),
    ("Dirección", "Address"),
    ("pública", "public"),
    ("privada", "private"),
    (
        "Si una máquina no tiene esa, se usa la otra",
        "If a machine does not have that one, the other is used",
    ),
    (
        "el de cada equipo (ansible_user)",
        "each host's own (ansible_user)",
    ),
    (
        "p. ej. ec2-user, ubuntu, azureuser",
        "e.g. ec2-user, ubuntu, azureuser",
    ),
    (
        "Para sus equipos que no traigan el suyo. Es el de «Valores para sus equipos…», donde \
         también se eligen la clave y los saltos.",
        "For its hosts that do not bring their own. It is the one in “Values for its hosts…”, \
         where the key and jump hosts are also chosen.",
    ),
    ("Las paradas", "Stopped ones"),
    ("se ven tenues", "are shown dimmed"),
    ("no se enseñan", "are not shown"),
    ("a mano", "by hand"),
    ("cada", "every"),
    (
        "minutos, mientras la aplicación esté abierta",
        "minutes, while the application is open",
    ),
    (
        "El fichero se lee directamente: no hace falta Ansible y no se ejecuta nada.",
        "The file is read directly: Ansible is not needed and nothing is run.",
    ),
    ("Orden que se lanza:", "Command that is run:"),
    (
        "Los grupos pasan a ser subcarpetas y etiquetas; de sus variables se usan ansible_host, \
         ansible_port, ansible_user y ansible_ssh_private_key_file. Nada del inventario se \
         ejecuta.",
        "Groups become subfolders and tags; of its variables, ansible_host, ansible_port, \
         ansible_user and ansible_ssh_private_key_file are used. Nothing in the inventory is run.",
    ),
    (
        "Se pregunta por SSH al nodo elegido, con su usuario y su autenticación. Hace falta un \
         usuario que pueda leer el clúster.",
        "The chosen node is asked over SSH, with its user and authentication. The user must be \
         able to read the cluster.",
    ),
    (
        "Usa la herramienta oficial, ya instalada y con la sesión iniciada en este equipo: \
         GodRemote no guarda credenciales de la nube. Sus etiquetas pasan a ser etiquetas de los \
         equipos.",
        "It uses the official tool, already installed and signed in on this computer: GodRemote \
         does not store cloud credentials. Its tags become tags of the hosts.",
    ),
    (
        "Sus equipos son de solo lectura (se pueden duplicar). El usuario, la clave, los saltos o \
         el color de todos ellos se ponen en «Valores para sus equipos…».",
        "Its hosts are read-only (they can be duplicated). The user, key, jump hosts or color for \
         all of them are set in “Values for its hosts…”.",
    ),
    ("Última actualización", "Last update"),
    (
        "{n} equipo(s) se han dejado fuera: sin una dirección válida, repetidos o de más",
        "{n} host(s) were left out: no valid address, repeated or too many",
    ),
    (
        "{n} salto(s) del inventario no se han podido usar (solo se entienden «-o \
         ProxyJump=equipo» y «-J equipo», con ese equipo en el inventario): ponlos en los valores \
         de la carpeta",
        "{n} jump host(s) in the inventory could not be used (only “-o ProxyJump=host” and “-J \
         host” are understood, with that host in the inventory): set them in the folder values",
    ),
];
