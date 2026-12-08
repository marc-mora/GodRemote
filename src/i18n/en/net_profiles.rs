//! (Véase `mod.rs`.) Perfiles de red.

pub(super) const T: super::Table = &[
    // --- El módulo: señales de la red y nombre del perfil ---
    ("sufijos DNS: {lista}", "DNS suffixes: {lista}"),
    ("red inalámbrica: {nombre}", "wireless network: {nombre}"),
    ("resuelven: {lista}", "resolve: {lista}"),
    (
        "no se ha reconocido nada de esta red",
        "nothing was recognized about this network",
    ),
    ("Perfil sin nombre", "Unnamed profile"),
    // --- Elegir el perfil ---
    ("Perfiles de red", "Network profiles"),
    ("Perfil activo", "Active profile"),
    (
        "Ninguno (los ajustes generales)",
        "None (the general settings)",
    ),
    (
        "Mientras hay un perfil activo manda su proxy de salida (aunque sea «sin proxy»). Las \
         conexiones abiertas no se tocan: el cambio vale para las siguientes",
        "While a profile is active, its outbound proxy wins (even \"no proxy\"). Open \
         connections are left alone: the change applies to the next ones",
    ),
    (
        "Un perfil guarda el proxy de salida, los saltos por defecto y el agente SSH de un sitio \
         (la oficina, casa, una VPN) y se cambia de uno a otro en un clic, aquí o en la barra de \
         estado. Lo que un equipo tenga en su ficha manda sobre el perfil.",
        "A profile keeps the outbound proxy, the default jump hosts and the SSH agent of one \
         place (the office, home, a VPN), and you switch between them with one click, here or in \
         the status bar. What a host has in its own card wins over the profile.",
    ),
    (
        "Elegir el perfil solo, según lo que se vea de este equipo",
        "Pick the profile automatically, from what this computer shows",
    ),
    (
        "Se miran los sufijos DNS y el nombre de la red inalámbrica de esta máquina, y si \
         resuelven los nombres que indique cada perfil. No se explora la red. Lo que elijas a \
         mano manda hasta que vuelvas a pedir la detección",
        "This computer's DNS suffixes and wireless network name are read, plus whether the names \
         each profile lists resolve. The network is never scanned. What you choose by hand wins \
         until you ask for detection again",
    ),
    ("🌐 Perfiles de red…", "🌐 Network profiles…"),
    (
        "Crear, cambiar o borrar perfiles",
        "Create, change or delete profiles",
    ),
    // --- Su ventana ---
    ("🌐 Perfiles de red", "🌐 Network profiles"),
    ("🔄 Reconocer la red", "🔄 Recognize the network"),
    (
        "Mira otra vez los sufijos DNS y la red inalámbrica de esta máquina, y si resuelven los \
         nombres de los perfiles",
        "Looks again at this machine's DNS suffixes and wireless network, and whether the \
         profiles' names resolve",
    ),
    ("Mirando la red…", "Looking at the network…"),
    (
        "De esta red se ve: {senales}",
        "This network shows: {senales}",
    ),
    ("{nombre}  (activo)", "{nombre}  (active)"),
    ("Nombre", "Name"),
    ("por ejemplo: Oficina", "for example: Office"),
    ("✔ Activar", "✔ Activate"),
    ("🗑 Borrar", "🗑 Delete"),
    (
        "Borra el perfil y la contraseña de su proxy",
        "Deletes the profile and its proxy password",
    ),
    (
        "Aún no hay perfiles de red.",
        "There are no network profiles yet.",
    ),
    ("➕ Nuevo perfil", "➕ New profile"),
    (
        "No se pueden tener más de {max} perfiles",
        "You cannot have more than {max} profiles",
    ),
    ("Perfil {n}", "Profile {n}"),
    // --- Los campos de un perfil ---
    ("Proxy de salida", "Outbound proxy"),
    ("Saltos por defecto", "Default jump hosts"),
    (
        "Los usan los equipos que no indiquen los suyos en su ficha ni los hereden de su \
         carpeta.",
        "Used by the hosts that neither set their own in their card nor inherit them from their \
         folder.",
    ),
    (
        "Este perfil elige el agente SSH",
        "This profile chooses the SSH agent",
    ),
    ("Agente SSH", "SSH agent"),
    ("Ruta del agente SSH", "SSH agent path"),
    ("la tubería de OpenSSH", "the OpenSSH pipe"),
    ("la de SSH_AUTH_SOCK", "the one in SSH_AUTH_SOCK"),
    (
        "El socket (en Windows, la tubería) del agente SSH que se usa en esta red. Si el perfil \
         viaja a otro equipo tuyo, la ruta tiene que valer también allí",
        "The socket (on Windows, the pipe) of the SSH agent used in this network. If the profile \
         travels to another of your computers, the path has to work there too",
    ),
    (
        "Al activarlo, buscar en el árbol",
        "When activated, search the tree for",
    ),
    ("Todos los equipos", "All hosts"),
    (
        "Al cambiar a este perfil, el buscador del árbol se rellena con una vista guardada, para \
         ver solo los equipos que hacen falta aquí. Se puede vaciar en cualquier momento",
        "When you switch to this profile, the tree search box is filled with a saved view, to \
         show only the hosts you need here. You can clear it at any time",
    ),
    (
        "No hay vistas guardadas: se crean en el árbol de equipos, con «🔎 Nueva vista…».",
        "There are no saved views: you create them in the host tree, with \"🔎 New view…\".",
    ),
    ("Reconocer esta red", "Recognize this network"),
    (
        "Con la detección puesta, se activa este perfil si cuadra alguna de estas señales de \
         este equipo. Déjalo vacío para elegirlo solo a mano.",
        "With detection on, this profile is activated if any of these signals from this computer \
         matches. Leave it empty to choose the profile by hand only.",
    ),
    ("Sufijos DNS", "DNS suffixes"),
    (
        "por ejemplo: corp.empresa.com",
        "for example: corp.company.com",
    ),
    (
        "Separados por comas. Valen los de este equipo y los que acaben en ellos",
        "Separated by commas. This computer's suffixes count, and so do those ending in them",
    ),
    ("Redes inalámbricas", "Wireless networks"),
    ("por ejemplo: Empresa-WiFi", "for example: Company-WiFi"),
    (
        "Nombres de red (SSID) separados por comas, sin distinguir mayúsculas",
        "Network names (SSID) separated by commas, ignoring case",
    ),
    ("Nombres que resuelven", "Names that resolve"),
    (
        "por ejemplo: intranet.empresa.com",
        "for example: intranet.company.com",
    ),
    (
        "Nombres que solo resuelven en esta red, separados por comas. Solo se pregunta por ellos \
         al DNS del sistema: no se conecta a nada",
        "Names that only resolve in this network, separated by commas. They are only looked up \
         in the system's DNS: nothing is connected to",
    ),
    // --- Cambiar de perfil y la barra de estado ---
    (
        "Perfil de red «{nombre}»: vale para las conexiones nuevas; las abiertas siguen como \
         están",
        "Network profile \"{nombre}\": it applies to new connections; the open ones stay as they \
         are",
    ),
    (
        "Sin perfil de red: valen los ajustes generales para las conexiones nuevas",
        "No network profile: the general settings apply to new connections",
    ),
    (
        "De esta red se ve: {senales}. Ningún perfil la reconoce: sigue el elegido a mano",
        "This network shows: {senales}. No profile recognizes it: the one chosen by hand stays",
    ),
    ("Sin perfil", "No profile"),
    (
        "Perfil de red «{nombre}». Pulsa para cambiar de perfil",
        "Network profile \"{nombre}\". Click to switch profile",
    ),
    (
        "Sin perfil de red: valen los ajustes generales. Pulsa para elegir uno",
        "No network profile: the general settings apply. Click to choose one",
    ),
    (
        "Sin perfil (los ajustes generales)",
        "No profile (the general settings)",
    ),
    // --- De dónde sale cada valor (proxy de los ajustes y ficha del equipo) ---
    (
        "Ahora manda el proxy del perfil de red «{perfil}»: esto es el proxy de cuando no hay \
         ningún perfil activo.",
        "The proxy of the \"{perfil}\" network profile wins right now: this is the proxy for \
         when no profile is active.",
    ),
    (
        "Ni el equipo ni su carpeta indican saltos: usa los del perfil de red «{perfil}». Lo que \
         pongas aquí manda sobre el perfil.",
        "Neither the host nor its folder sets jump hosts: it uses those of the \"{perfil}\" \
         network profile. What you set here wins over the profile.",
    ),
    (
        "Ahora el proxy lo pone el perfil de red «{perfil}»; esta casilla lo salta para este \
         equipo",
        "The proxy comes from the \"{perfil}\" network profile right now; this box skips it for \
         this host",
    ),
    (
        "Vale para el proxy de ⚙ Ajustes → Conexiones",
        "It applies to the proxy in ⚙ Settings → Connections",
    ),
    // --- Guardar ---
    ("No se pudo guardar: {error}", "Could not save: {error}"),
    (
        "No se pudieron guardar las preferencias: {error}",
        "Could not save the settings: {error}",
    ),
    (
        "Contraseña del proxy borrada del baúl",
        "Proxy password deleted from the vault",
    ),
    (
        "Contraseña del proxy guardada en el baúl",
        "Proxy password saved in the vault",
    ),
    // --- Sincronización: nombre del ajuste ---
    ("perfiles red", "network profiles"),
];
