//! (Véase `mod.rs`.) Diagnóstico de conexión: prueba paso a paso e informe exportable.

pub(super) const T: super::Table = &[
    (
        "Diagnóstico de conexión de GodRemote",
        "GodRemote connection diagnostics",
    ),
    ("Sistema: {os}", "System: {os}"),
    ("Fecha: {date}", "Date: {date}"),
    ("Equipo: {target}", "Host: {target}"),
    ("Autenticación: probada", "Authentication: tested"),
    ("Autenticación: no probada", "Authentication: not tested"),
    (
        "Nombres de equipos, direcciones, usuarios y rutas personales: ocultos",
        "Host names, addresses, users and personal paths: hidden",
    ),
    ("(texto del servidor omitido)", "(server text left out)"),
    (
        "Qué suele significar: {text}",
        "What it usually means: {text}",
    ),
    ("Qué probar: {text}", "What to try: {text}"),
    ("Resultado: {icon} {text}", "Result: {icon} {text}"),
    ("Resultado: sin terminar", "Result: not finished"),
    ("Diagnóstico detenido", "Diagnostics stopped"),
    ("{n} ms", "{n} ms"),
    ("{n} s", "{n} s"),
    (
        "El camino de saltos de este equipo no se puede montar.",
        "The jump host chain of this host cannot be built.",
    ),
    (
        "Edita el equipo (o su carpeta) y revisa la lista de saltos.",
        "Edit the host (or its folder) and check the list of jump hosts.",
    ),
    ("Falla en «{step}»", "Fails at “{step}”"),
    (
        "Falla en «{step}» ({section})",
        "Fails at “{step}” ({section})",
    ),
    (
        "Se llega al equipo, pero hay avisos: revísalos arriba",
        "The host can be reached, but there are warnings: check them above",
    ),
    (
        "Se llega al servidor; la autenticación no se ha probado",
        "The server can be reached; authentication was not tested",
    ),
    ("Todo correcto", "Everything is fine"),
    ("Configuración", "Configuration"),
    ("Protocolo: {protocol}", "Protocol: {protocol}"),
    ("Puerto serie: {target}", "Serial port: {target}"),
    ("Configuración resuelta", "Resolved configuration"),
    ("Dirección: {host}", "Address: {host}"),
    ("Puerto: {port}", "Port: {port}"),
    (
        "Usuario: el de la entrada de KeePass",
        "User: the one in the KeePass entry",
    ),
    ("Usuario: ninguno", "User: none"),
    (
        "Usuario: {user} (de la carpeta «{folder}»)",
        "User: {user} (from the folder “{folder}”)",
    ),
    ("Usuario: {user}", "User: {user}"),
    (
        "El equipo no tiene usuario: el servidor no sabrá con quién entras.",
        "The host has no user: the server will not know who you are logging in as.",
    ),
    (
        "Indica el usuario en la ficha del equipo o en su carpeta.",
        "Set the user in the host's settings or in its folder.",
    ),
    (
        "Autenticación: {method} (de la carpeta «{folder}»)",
        "Authentication: {method} (from the folder “{folder}”)",
    ),
    ("Autenticación: {method}", "Authentication: {method}"),
    ("Clave privada: {path}", "Private key: {path}"),
    ("Certificado: {path}", "Certificate: {path}"),
    ("Passphrase: de KeePass", "Passphrase: from KeePass"),
    (
        "Passphrase: guardada en el baúl",
        "Passphrase: saved in the vault",
    ),
    (
        "Passphrase: no guardada (se preguntará si la clave la tiene)",
        "Passphrase: not saved (it will be asked for if the key has one)",
    ),
    ("Contraseña: de KeePass", "Password: from KeePass"),
    (
        "Contraseña: guardada en el baúl",
        "Password: saved in the vault",
    ),
    (
        "Contraseña: no guardada (se preguntará)",
        "Password: not saved (it will be asked for)",
    ),
    (
        "Segundo factor: el código TOTP se rellena solo",
        "Second factor: the TOTP code is filled in automatically",
    ),
    (
        "Cliente: el RDP integrado",
        "Client: the built-in RDP client",
    ),
    (
        "Cliente: el RDP externo del sistema",
        "Client: the system's external RDP client",
    ),
    (
        "Saltos: ninguno (conexión directa)",
        "Jump hosts: none (direct connection)",
    ),
    (
        "Saltos: {path} (de la carpeta «{folder}»)",
        "Jump hosts: {path} (from the folder “{folder}”)",
    ),
    ("Saltos: {path}", "Jump hosts: {path}"),
    ("Proxy de salida: ninguno", "Outgoing proxy: none"),
    (
        "Proxy de salida: no lo usa el cliente RDP externo",
        "Outgoing proxy: not used by the external RDP client",
    ),
    (
        "Proxy de salida: no se usa (el equipo pide conexión directa)",
        "Outgoing proxy: not used (the host asks for a direct connection)",
    ),
    (
        "Proxy de salida: {kind} {proxy} (de ⚙ Ajustes)",
        "Outgoing proxy: {kind} {proxy} (from ⚙ Settings)",
    ),
    (", usuario {user}", ", user {user}"),
    (
        "Proxy de salida: no se usa para este destino (está entre las excepciones o es este mismo equipo)",
        "Outgoing proxy: not used for this destination (it is one of the exceptions or this computer)",
    ),
    ("Tiempo de espera agotado", "Timed out"),
    ("Saltos", "Jump hosts"),
    (
        "Salto {n} de {total}: {name}",
        "Jump host {n} of {total}: {name}",
    ),
    ("Seguir hasta el destino", "Go on to the destination"),
    (
        "Para pasar por un salto hay que autenticarse en él: marca «Probar también la autenticación» y repite el diagnóstico.",
        "To go through a jump host you have to authenticate on it: tick “Test authentication too” and run the diagnostics again.",
    ),
    ("Destino: {name}", "Destination: {name}"),
    (
        "Sin autenticarse no se puede abrir un canal",
        "A channel cannot be opened without authenticating",
    ),
    (
        "Conexión desde el salto anterior",
        "Connection from the previous jump host",
    ),
    (
        "El salto anterior no ha podido abrir la conexión con este equipo.",
        "The previous jump host could not open the connection to this host.",
    ),
    (
        "Comprueba la dirección y el puerto tal como se ven desde el salto, y que el salto permite reenviar conexiones (AllowTcpForwarding en su sshd_config).",
        "Check the address and port as seen from the jump host, and that the jump host allows forwarding connections (AllowTcpForwarding in its sshd_config).",
    ),
    (
        "El salto ha abierto la conexión con {host}:{port} (el nombre lo resuelve el salto)",
        "The jump host opened the connection to {host}:{port} (the name is resolved by the jump host)",
    ),
    (
        "{host} ya es una dirección IP: no hace falta el DNS",
        "{host} is already an IP address: DNS is not needed",
    ),
    (
        "El nombre no se puede traducir a una dirección: está mal escrito, no existe en el DNS que usa este equipo o este equipo no tiene red.",
        "The name cannot be turned into an address: it is misspelt, it does not exist in the DNS this computer uses, or this computer has no network.",
    ),
    (
        "Comprueba el nombre o prueba con la dirección IP. Si es un nombre de la red de la empresa, conecta la VPN o revisa el DNS (nslookup nombre).",
        "Check the name or try the IP address. If it is a name on your company's network, connect the VPN or check the DNS (nslookup name).",
    ),
    ("El equipo no tiene dirección", "The host has no address"),
    (
        "El DNS no ha dado ninguna dirección para {host}",
        "DNS returned no address for {host}",
    ),
    ("IPv4: {ip}", "IPv4: {ip}"),
    ("IPv6: {ip}", "IPv6: {ip}"),
    ("Direcciones de {host}:", "Addresses of {host}:"),
    (
        "No se pudo resolver {host}: {e}",
        "Could not resolve {host}: {e}",
    ),
    (
        "El DNS no ha contestado en {secs} s",
        "DNS did not answer within {secs} s",
    ),
    (
        "rechazada: el equipo contesta, pero nadie escucha en ese puerto",
        "refused: the host answers, but nothing is listening on that port",
    ),
    (
        "sin respuesta: no hay camino hasta esa dirección (red o equipo inalcanzable)",
        "no answer: there is no route to that address (network or host unreachable)",
    ),
    (
        "tiempo agotado: nadie ha contestado en {secs} s",
        "timed out: nothing answered within {secs} s",
    ),
    (
        "El equipo existe y contesta, pero nada escucha en ese puerto (o un cortafuegos rechaza la conexión).",
        "The host exists and answers, but nothing is listening on that port (or a firewall rejects the connection).",
    ),
    (
        "Comprueba el puerto, que el servicio está en marcha en el servidor y las reglas de su cortafuegos.",
        "Check the port, that the service is running on the server, and its firewall rules.",
    ),
    (
        "No hay camino hasta esa dirección desde este equipo.",
        "There is no route to that address from this computer.",
    ),
    (
        "Comprueba la red, la VPN o las rutas. Si el equipo está en otra red, quizá haga falta un salto.",
        "Check the network, the VPN or the routes. If the host is on another network, a jump host may be needed.",
    ),
    (
        "Nadie contesta: el equipo está apagado, la dirección no es la suya o un cortafuegos descarta los paquetes sin avisar.",
        "Nothing answers: the host is off, the address is not its own, or a firewall silently drops the packets.",
    ),
    (
        "Comprueba que el equipo está encendido y su dirección; revisa los cortafuegos (y los grupos de seguridad, si está en la nube); prueba desde otra red.",
        "Check that the host is on and its address; check the firewalls (and the security groups, if it is in the cloud); try from another network.",
    ),
    (
        "El sistema no ha podido abrir la conexión.",
        "The system could not open the connection.",
    ),
    (
        "Lee el mensaje de error y comprueba la red de este equipo.",
        "Read the error message and check this computer's network.",
    ),
    (
        "{address}: conectado en {time}",
        "{address}: connected in {time}",
    ),
    ("{address}: {what}", "{address}: {what}"),
    (
        "No se prueban las otras {n} direcciones",
        "The other {n} addresses are not tried",
    ),
    ("DNS del proxy", "Proxy DNS"),
    ("TCP con el proxy", "TCP to the proxy"),
    ("Proxy {kind}", "Proxy {kind}"),
    (
        "El proxy no ha abierto el camino hasta el equipo.",
        "The proxy did not open the way to the host.",
    ),
    (
        "Revisa ⚙ Ajustes ➡ Proxy de salida (servidor, puerto, usuario y contraseña), pregunta si el proxy deja conectar con ese puerto o añade el equipo a «Sin proxy para».",
        "Check ⚙ Settings ➡ Outgoing proxy (server, port, user and password), ask whether the proxy allows connecting to that port, or add the host to “No proxy for”.",
    ),
    (
        "El proxy ha abierto el camino hasta {host}:{port} (el nombre lo resuelve el proxy)",
        "The proxy opened the way to {host}:{port} (the name is resolved by the proxy)",
    ),
    (
        "El proxy no ha contestado en {secs} s",
        "The proxy did not answer within {secs} s",
    ),
    ("Saludo SSH", "SSH greeting"),
    (
        "El servidor no ha enviado nada en {secs} s",
        "The server sent nothing within {secs} s",
    ),
    (
        "El intercambio de claves no ha terminado en {secs} s",
        "The key exchange did not finish within {secs} s",
    ),
    (
        "El servidor se presenta como «{id}»",
        "The server introduces itself as “{id}”",
    ),
    (
        "El servidor se ha presentado, pero el intercambio de claves no ha terminado: puede que no haya algoritmos en común o que el servidor haya cortado la conexión (MaxStartups, fail2ban, TCP Wrappers…).",
        "The server introduced itself, but the key exchange did not finish: there may be no algorithms in common, or the server cut the connection (MaxStartups, fail2ban, TCP Wrappers…).",
    ),
    (
        "Mira el registro del servidor (journalctl -u ssh) y prueba con «ssh -vvv» desde este equipo.",
        "Look at the server's log (journalctl -u ssh) and try “ssh -vvv” from this computer.",
    ),
    (
        "Lo que contesta no es un servidor SSH",
        "What answers is not an SSH server",
    ),
    (
        "En ese puerto hay otro servicio, no un servidor SSH.",
        "Another service is on that port, not an SSH server.",
    ),
    (
        "Comprueba el puerto del equipo (el de SSH suele ser el 22).",
        "Check the host's port (SSH usually uses 22).",
    ),
    (
        "La conexión se abre, pero el servidor no se presenta: quizá en ese puerto no hay un servidor SSH, o está saturado o la corta (fail2ban, TCP Wrappers…).",
        "The connection opens, but the server does not introduce itself: maybe there is no SSH server on that port, or it is overloaded or cutting the connection (fail2ban, TCP Wrappers…).",
    ),
    (
        "Comprueba el puerto y mira el registro del servidor (journalctl -u ssh).",
        "Check the port and look at the server's log (journalctl -u ssh).",
    ),
    ("incluido en el cifrado", "built into the cipher"),
    ("Intercambio de claves: {name}", "Key exchange: {name}"),
    ("Clave de host: {name}", "Host key: {name}"),
    ("Cifrado: {name}", "Cipher: {name}"),
    ("MAC: {name}", "MAC: {name}"),
    (
        "MAC: {to_server} (de aquí al servidor), {from_server} (del servidor aquí)",
        "MAC: {to_server} (from here to the server), {from_server} (from the server to here)",
    ),
    ("Compresión: zlib", "Compression: zlib"),
    ("Compresión: no", "Compression: no"),
    ("Algoritmos acordados", "Negotiated algorithms"),
    (
        "No se conocen: el intercambio de claves no ha llegado a terminar",
        "Unknown: the key exchange did not get to finish",
    ),
    ("Clave del servidor", "Server key"),
    (
        "{algorithm}, huella {fingerprint}",
        "{algorithm}, fingerprint {fingerprint}",
    ),
    (
        "El servidor presenta un certificado de host, que GodRemote no admite.",
        "The server presents a host certificate, which GodRemote does not support.",
    ),
    (
        "Configura el servidor para que presente también su clave sin certificado.",
        "Configure the server to also present its key without a certificate.",
    ),
    (
        "Coincide con la guardada en known_hosts",
        "It matches the one saved in known_hosts",
    ),
    (
        "Nueva: no está en known_hosts. No se ha guardado: al conectar se te preguntará si confías en ella.",
        "New: it is not in known_hosts. It has not been saved: when you connect you will be asked whether you trust it.",
    ),
    (
        "Es la primera vez que este equipo se conecta a ese servidor (o known_hosts no lo tiene).",
        "This is the first time this computer connects to that server (or known_hosts does not have it).",
    ),
    (
        "Compara la huella con la que te dé el administrador del servidor antes de aceptarla.",
        "Compare the fingerprint with the one the server's administrator gives you before accepting it.",
    ),
    (
        "Nueva: la has aceptado y se ha guardado en known_hosts",
        "New: you accepted it and it has been saved in known_hosts",
    ),
    (
        "Has rechazado la clave nueva del servidor.",
        "You rejected the server's new key.",
    ),
    (
        "Si no la esperabas, pregunta al administrador del servidor por su huella antes de aceptarla.",
        "If you did not expect it, ask the server's administrator for its fingerprint before accepting it.",
    ),
    (
        "La clave del servidor no es la que se guardó: o el servidor se ha reinstalado o ha cambiado de clave, o alguien se hace pasar por él.",
        "The server's key is not the one that was saved: either the server was reinstalled or changed its key, or someone is impersonating it.",
    ),
    (
        "Pregunta al administrador si la clave ha cambiado. Si es así, quita la línea antigua de known_hosts (ssh-keygen -R equipo) y vuelve a conectar; si no, no conectes.",
        "Ask the administrator whether the key has changed. If it has, remove the old line from known_hosts (ssh-keygen -R host) and connect again; if not, do not connect.",
    ),
    (
        "No se ha podido leer el fichero known_hosts.",
        "The known_hosts file could not be read.",
    ),
    (
        "Comprueba sus permisos y que no esté dañado.",
        "Check its permissions and that it is not damaged.",
    ),
    ("Métodos de autenticación", "Authentication methods"),
    (
        "El servidor deja entrar sin autenticarse (método «none»)",
        "The server lets you in without authenticating (method “none”)",
    ),
    (
        "Cualquiera que llegue a ese puerto puede entrar como ese usuario.",
        "Anyone who reaches that port can log in as that user.",
    ),
    (
        "Si no es a propósito, revisa la configuración del servidor.",
        "If this is not on purpose, check the server's configuration.",
    ),
    (
        "El servidor no dice qué métodos admite",
        "The server does not say which methods it supports",
    ),
    (
        "El servidor admite: {methods}",
        "The server supports: {methods}",
    ),
    (
        "Configurado en el equipo: {method}",
        "Set in the host: {method}",
    ),
    (
        "El servidor no ofrece el método configurado en el equipo.",
        "The server does not offer the method set in the host.",
    ),
    (
        "Cambia la autenticación del equipo o actívala en el servidor (PasswordAuthentication, KbdInteractiveAuthentication o PubkeyAuthentication en sshd_config).",
        "Change the host's authentication or enable it on the server (PasswordAuthentication, KbdInteractiveAuthentication or PubkeyAuthentication in sshd_config).",
    ),
    (
        "El servidor no ha contestado a la consulta: {e}",
        "The server did not answer the query: {e}",
    ),
    (
        "El servidor no ha contestado en {secs} s",
        "The server did not answer within {secs} s",
    ),
    (
        "No hace falta: el servidor no la pide",
        "Not needed: the server does not ask for it",
    ),
    (
        "No se ha probado: marca «Probar también la autenticación» para probarla",
        "Not tested: tick “Test authentication too” to test it",
    ),
    ("KeePass: {problem}", "KeePass: {problem}"),
    (
        "Aceptada: {method}, como «{user}»",
        "Accepted: {method}, as “{user}”",
    ),
    (
        "El servidor no ha aceptado el usuario o la contraseña (o el código del segundo factor).",
        "The server did not accept the user or the password (or the second-factor code).",
    ),
    (
        "Comprueba el usuario y la contraseña; si la guardada ya no vale, bórrala en el visor del baúl para que se pregunte. Varios intentos fallidos seguidos pueden bloquear la cuenta.",
        "Check the user and the password; if the saved one is no longer valid, delete it in the vault viewer so that it is asked for. Several failed attempts in a row can lock the account.",
    ),
    (
        "El servidor no ha aceptado la clave.",
        "The server did not accept the key.",
    ),
    (
        "Comprueba que su parte pública está en ~/.ssh/authorized_keys del usuario en el servidor, con permisos correctos, y que es la clave que toca.",
        "Check that its public part is in the user's ~/.ssh/authorized_keys on the server, with the right permissions, and that it is the right key.",
    ),
    (
        "Ninguna clave del agente ha valido.",
        "None of the agent's keys worked.",
    ),
    (
        "Comprueba con «ssh-add -l» qué claves tiene el agente y que la pública de alguna está en ~/.ssh/authorized_keys del usuario en el servidor.",
        "Check with “ssh-add -l” which keys the agent has and that the public part of one of them is in the user's ~/.ssh/authorized_keys on the server.",
    ),
    ("Canal SFTP", "SFTP channel"),
    (
        "Canal de sesión y orden de prueba",
        "Session channel and test command",
    ),
    (
        "Se ha entrado, pero el servidor no deja abrir una sesión o ejecutar órdenes (ForceCommand, una shell que no vale, límite de sesiones…).",
        "You got in, but the server does not allow opening a session or running commands (ForceCommand, an invalid shell, a session limit…).",
    ),
    (
        "Prueba a entrar con ssh y mira el registro del servidor.",
        "Try logging in with ssh and look at the server's log.",
    ),
    (
        "El servidor no ofrece SFTP",
        "The server does not offer SFTP",
    ),
    (
        "El servidor SSH no tiene activado el subsistema SFTP.",
        "The SSH server does not have the SFTP subsystem enabled.",
    ),
    (
        "Revisa la línea «Subsystem sftp» de su sshd_config.",
        "Check the “Subsystem sftp” line in its sshd_config.",
    ),
    (
        "El servidor no ha aceptado ejecutar la orden",
        "The server did not accept running the command",
    ),
    (
        "El servidor ha abierto el subsistema SFTP",
        "The server opened the SFTP subsystem",
    ),
    (
        "El servidor ha abierto un canal y ha ejecutado «true» (código 0)",
        "The server opened a channel and ran “true” (code 0)",
    ),
    (
        "La orden «true» ha terminado con código {code}",
        "The command “true” ended with code {code}",
    ),
    (
        "El canal se ha cerrado sin código de salida",
        "The channel closed without an exit code",
    ),
    ("Primeros bytes", "First bytes"),
    (
        "La conexión está abierta, pero el servidor calla: hay servicios que no dicen nada hasta que se escribe algo, y otros que no son Telnet.",
        "The connection is open, but the server is silent: some services say nothing until something is typed, and others are not Telnet.",
    ),
    (
        "Conecta y pulsa Intro; si no contesta, comprueba el puerto.",
        "Connect and press Enter; if it does not answer, check the port.",
    ),
    (
        "El servidor ha cerrado la conexión nada más abrirla",
        "The server closed the connection as soon as it was opened",
    ),
    (
        "El servidor no acepta conexiones de este equipo (TCP Wrappers, un límite de conexiones…) o el servicio está fallando.",
        "The server does not accept connections from this computer (TCP Wrappers, a connection limit…) or the service is failing.",
    ),
    (
        "Mira el registro del servidor.",
        "Look at the server's log.",
    ),
    ("Recibidos {n} bytes", "{n} bytes received"),
    (
        "El servidor negocia opciones de Telnet",
        "The server negotiates Telnet options",
    ),
    (
        "Sin negociación de Telnet: puede que no sea un servidor Telnet",
        "No Telnet negotiation: it may not be a Telnet server",
    ),
    ("ninguna", "none"),
    (
        "autenticación VNC (contraseña)",
        "VNC authentication (password)",
    ),
    ("tipo {n}", "type {n}"),
    ("Protocolo RFB (VNC)", "RFB protocol (VNC)"),
    (
        "En ese puerto no hay un servidor VNC, o no ha seguido el protocolo.",
        "There is no VNC server on that port, or it did not follow the protocol.",
    ),
    (
        "Comprueba el puerto (el de VNC suele ser el 5900 más el número de pantalla).",
        "Check the port (VNC usually uses 5900 plus the display number).",
    ),
    (
        "El servidor ha cerrado la conexión sin presentarse",
        "The server closed the connection without introducing itself",
    ),
    (
        "Lo que contesta no es un servidor VNC",
        "What answers is not a VNC server",
    ),
    (
        "En ese puerto hay otro servicio, no un servidor VNC.",
        "Another service is on that port, not a VNC server.",
    ),
    (
        "Versión del servidor: RFB {major}.{minor}",
        "Server version: RFB {major}.{minor}",
    ),
    (
        "Versión acordada: RFB 3.{ours}",
        "Agreed version: RFB 3.{ours}",
    ),
    (
        "El servidor ha rechazado la conexión: {reason}",
        "The server refused the connection: {reason}",
    ),
    (
        "El servidor VNC no acepta conexiones ahora (demasiados intentos fallidos, otro cliente conectado…).",
        "The VNC server is not accepting connections right now (too many failed attempts, another client connected…).",
    ),
    (
        "Espera un poco o revisa la configuración del servidor.",
        "Wait a little or check the server's configuration.",
    ),
    (
        "Tipos de seguridad que ofrece: {types}",
        "Security types it offers: {types}",
    ),
    (
        "Se usaría: ninguna (sin contraseña)",
        "Would use: none (no password)",
    ),
    (
        "Se usaría: autenticación VNC (contraseña)",
        "Would use: VNC authentication (password)",
    ),
    (
        "Ninguno de los que admite GodRemote",
        "None of those GodRemote supports",
    ),
    (
        "GodRemote solo admite «ninguna» y «autenticación VNC» (contraseña): con este servidor no podrá entrar.",
        "GodRemote only supports “none” and “VNC authentication” (password): it will not be able to log in to this server.",
    ),
    (
        "Configura en el servidor una contraseña VNC clásica, o usa un túnel SSH hasta un servidor VNC que la tenga.",
        "Set a classic VNC password on the server, or use an SSH tunnel to a VNC server that has one.",
    ),
    (
        "seguridad RDP estándar (sin TLS)",
        "standard RDP security (no TLS)",
    ),
    ("TLS con NLA (CredSSP)", "TLS with NLA (CredSSP)"),
    (
        "TLS con NLA (CredSSP ampliado)",
        "TLS with NLA (extended CredSSP)",
    ),
    ("protocolo {n}", "protocol {n}"),
    ("el servidor exige TLS", "the server requires TLS"),
    (
        "el servidor no admite TLS: solo la seguridad RDP estándar",
        "the server does not support TLS: only standard RDP security",
    ),
    (
        "el servidor dice que la petición no es coherente",
        "the server says the request is inconsistent",
    ),
    (
        "el servidor exige NLA (autenticación de red)",
        "the server requires NLA (network level authentication)",
    ),
    (
        "el servidor exige TLS con certificado de cliente",
        "the server requires TLS with a client certificate",
    ),
    (
        "el servidor rechaza la negociación (código {code})",
        "the server rejects the negotiation (code {code})",
    ),
    (
        "El servidor ha cerrado la conexión sin contestar a la negociación",
        "The server closed the connection without answering the negotiation",
    ),
    (
        "Lo que contesta no es un servidor RDP",
        "What answers is not an RDP server",
    ),
    ("Negociación X.224", "X.224 negotiation"),
    (
        "En ese puerto no hay un servidor RDP, o no ha seguido el protocolo.",
        "There is no RDP server on that port, or it did not follow the protocol.",
    ),
    (
        "Comprueba el puerto (el de RDP suele ser el 3389) y que el Escritorio remoto está activado.",
        "Check the port (RDP usually uses 3389) and that Remote Desktop is enabled.",
    ),
    (
        "Pidiendo TLS o NLA, el servidor elige: {protocol}",
        "Asked for TLS or NLA, the server chooses: {protocol}",
    ),
    ("Pidiendo TLS o NLA: {why}", "Asked for TLS or NLA: {why}"),
    (
        "El servidor no negocia: solo admite la seguridad RDP estándar (sin TLS)",
        "The server does not negotiate: it only supports standard RDP security (no TLS)",
    ),
    ("Exige NLA: sí", "Requires NLA: yes"),
    (
        "Exige NLA: no (también acepta TLS sin NLA)",
        "Requires NLA: no (it also accepts TLS without NLA)",
    ),
    ("Pidiendo solo TLS: {why}", "Asked for TLS only: {why}"),
    (
        "Pidiendo solo TLS, contesta: {answer}",
        "Asked for TLS only, it answers: {answer}",
    ),
    (
        "No se ha podido preguntar si exige NLA: {error}",
        "Could not ask whether it requires NLA: {error}",
    ),
    (
        "No se ha podido preguntar si exige NLA: no contesta",
        "Could not ask whether it requires NLA: no answer",
    ),
    ("Admite NLA: no", "Supports NLA: no"),
    (
        "Admite también la seguridad RDP estándar, sin TLS (débil)",
        "It also accepts standard RDP security, without TLS (weak)",
    ),
    (
        "El servidor deja conectar sin TLS, con un cifrado antiguo y sin comprobar su identidad.",
        "The server allows connecting without TLS, with old encryption and without checking its identity.",
    ),
    (
        "En el servidor, exige TLS o NLA (en Windows: «Requerir el uso de una capa de seguridad específica» en las directivas de Escritorio remoto).",
        "On the server, require TLS or NLA (on Windows: “Require use of specific security layer” in the Remote Desktop policies).",
    ),
    (
        "No admite la seguridad RDP estándar (sin TLS)",
        "It does not accept standard RDP security (no TLS)",
    ),
    (
        "No se ha podido preguntar por la seguridad estándar: {error}",
        "Could not ask about standard security: {error}",
    ),
    (
        "No se ha podido preguntar por la seguridad estándar: no contesta",
        "Could not ask about standard security: no answer",
    ),
    (
        "El servidor solo admite la seguridad RDP estándar, sin TLS: es antigua y débil.",
        "The server only supports standard RDP security, without TLS: it is old and weak.",
    ),
    (
        "Activa TLS o NLA en el servidor; el cliente RDP integrado no se conecta sin ellos.",
        "Enable TLS or NLA on the server; the built-in RDP client does not connect without them.",
    ),
    ("Certificado TLS", "TLS certificate"),
    (
        "Esta edición no incluye el cliente RDP integrado: el certificado lo comprueba el cliente externo",
        "This edition does not include the built-in RDP client: the certificate is checked by the external client",
    ),
    (
        "Este equipo usa el cliente RDP externo, que comprueba el certificado por su cuenta",
        "This host uses the external RDP client, which checks the certificate itself",
    ),
    (
        "La negociación TLS con el servidor no ha terminado.",
        "The TLS negotiation with the server did not finish.",
    ),
    (
        "Comprueba que el servidor tiene un certificado y que admite TLS 1.2 o posterior.",
        "Check that the server has a certificate and supports TLS 1.2 or later.",
    ),
    ("Acordado: {agreed}", "Agreed: {agreed}"),
    (
        "Huella del certificado: {fingerprint}",
        "Certificate fingerprint: {fingerprint}",
    ),
    ("Coincide con el guardado", "It matches the saved one"),
    (
        "Nuevo: no hay ninguno guardado para este equipo; al conectar se te preguntará si confías en él",
        "New: none is saved for this host; when you connect you will be asked whether you trust it",
    ),
    (
        "Es la primera vez que este equipo se conecta a ese servidor RDP.",
        "This is the first time this computer connects to that RDP server.",
    ),
    (
        "Compara la huella con la que te dé el administrador del servidor antes de aceptarlo.",
        "Compare the fingerprint with the one the server's administrator gives you before accepting it.",
    ),
    (
        "El certificado del servidor no es el que se guardó: o se ha renovado, o alguien se hace pasar por el servidor.",
        "The server's certificate is not the one that was saved: either it was renewed, or someone is impersonating the server.",
    ),
    (
        "Pregunta al administrador si el certificado ha cambiado antes de volver a conectar.",
        "Ask the administrator whether the certificate has changed before connecting again.",
    ),
    ("Puerto serie: {device}", "Serial port: {device}"),
    ("El puerto existe", "The port exists"),
    ("No se encuentra {device}", "{device} cannot be found"),
    (
        "El dispositivo no existe en este equipo: el adaptador no está conectado o tiene otro nombre.",
        "The device does not exist on this computer: the adapter is not plugged in or has another name.",
    ),
    (
        "Conecta el adaptador y elige el puerto de la lista de la ficha del equipo.",
        "Plug in the adapter and pick the port from the list in the host's settings.",
    ),
    (
        "Este equipo no ve ningún puerto serie",
        "This computer sees no serial port",
    ),
    (
        "Puertos que se ven en este equipo: {ports}",
        "Ports seen on this computer: {ports}",
    ),
    ("Abrir el puerto", "Open the port"),
    (
        "Abierto ({target}) y cerrado",
        "Opened ({target}) and closed",
    ),
    (
        "El puerto existe, pero no se ha podido abrir.",
        "The port exists, but it could not be opened.",
    ),
    (
        "Comprueba que ningún otro programa lo tiene abierto y que tienes permiso para usarlo (en Linux, el grupo dialout: sudo usermod -aG dialout $USER, y volver a entrar).",
        "Check that no other program has it open and that you are allowed to use it (on Linux, the dialout group: sudo usermod -aG dialout $USER, then log in again).",
    ),
    ("equipo-{n}", "host-{n}"),
    ("ip-{n}", "ip-{n}"),
    ("usuario-{n}", "user-{n}"),
    ("carpeta-{n}", "folder-{n}"),
    ("ruta-{n}", "path-{n}"),
    (
        "Diagnóstico de conexión: {name}",
        "Connection diagnostics: {name}",
    ),
    ("La pestaña dice: {error}", "The tab says: {error}"),
    ("Probar también la autenticación", "Test authentication too"),
    (
        "Puede pedir un segundo factor o contar como un intento fallido en el servidor. Usa las credenciales como una conexión normal (baúl, agente, KeePass…).",
        "It may ask for a second factor or count as a failed attempt on the server. It uses the credentials like a normal connection (vault, agent, KeePass…).",
    ),
    ("⟳ Repetir", "⟳ Run again"),
    ("▶ Empezar", "▶ Start"),
    (
        "Para pasar por los saltos hay que autenticarse en ellos: sin probar la autenticación solo se llega al primero.",
        "To go through the jump hosts you have to authenticate on them: without testing authentication only the first one is reached.",
    ),
    (
        "Se prueba la conexión con este equipo paso a paso, como al conectar, sin abrir ninguna pestaña. Solo se usan su dirección y su puerto (y los de sus saltos).",
        "The connection to this host is tested step by step, as when connecting, without opening any tab. Only its address and port (and those of its jump hosts) are used.",
    ),
    (
        "Copia el informe al portapapeles",
        "Copies the report to the clipboard",
    ),
    ("💾 Exportar informe…", "💾 Export report…"),
    ("Ocultar nombres y direcciones", "Hide names and addresses"),
    (
        "Cambia los nombres de los equipos, las direcciones IP, los usuarios, las carpetas y las rutas personales por marcadores (equipo-1, ip-1, usuario-1…). Las contraseñas, las claves y los códigos no van nunca en el informe.",
        "Replaces host names, IP addresses, users, folders and personal paths with placeholders (host-1, ip-1, user-1…). Passwords, keys and codes never go into the report.",
    ),
    (
        "Exportar el informe del diagnóstico",
        "Export the diagnostics report",
    ),
    ("diagnostico-conexion.txt", "connection-diagnostics.txt"),
    ("🩺 Probar conexión…", "🩺 Test connection…"),
    (
        "Recorre paso a paso la conexión con este equipo y dice dónde falla y por qué",
        "Goes through the connection to this host step by step and says where and why it fails",
    ),
    ("🩺 Diagnosticar", "🩺 Diagnose"),
    (
        "Prueba la conexión paso a paso para ver dónde falla",
        "Tests the connection step by step to see where it fails",
    ),
    (
        "Prueba la conexión con lo que hay en la ficha, sin guardarla",
        "Tests the connection with what is in these settings, without saving them",
    ),
];
