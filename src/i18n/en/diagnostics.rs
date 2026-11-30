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
        "Puede pedir un segundo factor o contar como un intento fallido en el servidor. Usa las credenciales como una conexión normal (baúl, agente, KeePass, Bitwarden…).",
        "It may ask for a second factor or count as a failed attempt on the server. It uses the credentials like a normal connection (vault, agent, KeePass, Bitwarden…).",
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
    // --- Configuración: Bitwarden y FTP (diagnostics.rs) ----------------------
    (
        "Usuario: el de la entrada de Bitwarden",
        "User: the one in the Bitwarden entry",
    ),
    ("Passphrase: de Bitwarden", "Passphrase: from Bitwarden"),
    ("Contraseña: de Bitwarden", "Password: from Bitwarden"),
    (
        "Segundo factor: el TOTP de la entrada de KeePass, si lo trae",
        "Second factor: the KeePass entry's TOTP, if it has one",
    ),
    (
        "Segundo factor: el TOTP de la entrada de Bitwarden, si lo trae",
        "Second factor: the Bitwarden entry's TOTP, if it has one",
    ),
    (
        "Usuario: anonymous (entrada anónima)",
        "User: anonymous (anonymous login)",
    ),
    ("Cifrado: {security}", "Encryption: {security}"),
    (
        "Contraseña: ninguna (entrada anónima)",
        "Password: none (anonymous login)",
    ),
    (
        "Aviso antes de enviar la contraseña sin cifrar: desactivado para este equipo",
        "Warning before sending the password unencrypted: turned off for this host",
    ),
    ("entrada-{n}", "entry-{n}"),
    // --- FTP en la edición reforzada (diagnostics/probes.rs) ------------------
    (
        "Esta edición («SSH reforzada») no tiene FTP: el puerto contesta, pero no se puede probar más ni conectar",
        "This edition (hardened SSH) has no FTP: the port answers, but nothing more can be tested and it cannot connect",
    ),
    (
        "La edición «SSH reforzada» no incluye FTP ni TLS.",
        "The hardened SSH edition includes neither FTP nor TLS.",
    ),
    (
        "Usa la edición completa de GodRemote para conectar con este equipo.",
        "Use the full edition of GodRemote to connect to this host.",
    ),
    // --- FTP y FTPS (diagnostics/ftp.rs) -------------------------------------
    ("TLS (FTPS implícito)", "TLS (implicit FTPS)"),
    (
        "El servidor no negocia TLS nada más conectar.",
        "The server does not negotiate TLS as soon as it connects.",
    ),
    (
        "Comprueba el puerto (el de FTPS implícito suele ser el 990). Si el servidor escucha en el 21, prueba «FTPS explícito (AUTH TLS)».",
        "Check the port (implicit FTPS usually uses 990). If the server listens on 21, try “Explicit FTPS (AUTH TLS)”.",
    ),
    (
        "Sin cifrar (entrada anónima: no se envía ninguna contraseña)",
        "Unencrypted (anonymous login: no password is sent)",
    ),
    (
        "Sin cifrar: la contraseña y los ficheros viajan en claro",
        "Unencrypted: the password and the files travel in clear text",
    ),
    (
        "Cualquiera que vea el tráfico (la wifi, la red de la oficina, un proveedor…) puede leer la contraseña y los ficheros.",
        "Anyone who can see the traffic (the Wi-Fi, the office network, a provider…) can read the password and the files.",
    ),
    (
        "Si el servidor admite TLS, elige «FTPS explícito (AUTH TLS)» en la ficha del equipo; si no, úsalo solo en redes de confianza.",
        "If the server supports TLS, choose “Explicit FTPS (AUTH TLS)” in the host's settings; if not, use it only on trusted networks.",
    ),
    (
        "Canal de datos (modo pasivo)",
        "Data channel (passive mode)",
    ),
    (
        "No se ha enviado la contraseña: viajaría en claro. Al conectar se avisa antes de enviarla; si allí eliges «No volver a avisar para este equipo», el diagnóstico también la probará.",
        "The password was not sent: it would travel in clear text. When connecting you are warned before it is sent; if you choose “Don't warn again for this host” there, the diagnostics will test it too.",
    ),
    (
        "Sin entrar no se puede abrir un canal de datos",
        "A data channel cannot be opened without logging in",
    ),
    ("Saludo FTP", "FTP greeting"),
    (
        "La conexión se abre, pero el servidor no saluda: quizá en ese puerto no hay un servidor FTP, o espera TLS desde el primer momento (FTPS implícito).",
        "The connection opens, but the server does not greet: maybe there is no FTP server on that port, or it expects TLS from the start (implicit FTPS).",
    ),
    (
        "Comprueba el puerto (el de FTP suele ser el 21). Si es el 990, elige «FTPS implícito (puerto 990)».",
        "Check the port (FTP usually uses 21). If it is 990, choose “Implicit FTPS (port 990)”.",
    ),
    (
        "Comprueba el puerto (el de FTP suele ser el 21).",
        "Check the port (FTP usually uses 21).",
    ),
    (
        "Lo que contesta no es un servidor FTP",
        "What answers is not an FTP server",
    ),
    (
        "En ese puerto hay otro servicio, no un servidor FTP.",
        "Another service is on that port, not an FTP server.",
    ),
    (
        "Comprueba el puerto (el de FTP suele ser el 21, y el de FTPS implícito, el 990).",
        "Check the port (FTP usually uses 21, and implicit FTPS 990).",
    ),
    (
        "El servidor no acepta la conexión (código {code})",
        "The server does not accept the connection (code {code})",
    ),
    (
        "El servidor está lleno o no acepta conexiones de este equipo ahora (límite de conexiones, o de conexiones por dirección…).",
        "The server is full or does not accept connections from this computer right now (a limit on connections, or on connections per address…).",
    ),
    (
        "Espera un poco o revisa los límites del servidor.",
        "Wait a little or check the server's limits.",
    ),
    ("El servidor saluda (220)", "The server greets (220)"),
    ("Cifrado (AUTH TLS)", "Encryption (AUTH TLS)"),
    (
        "El servidor no acepta AUTH TLS: {reply}",
        "The server does not accept AUTH TLS: {reply}",
    ),
    (
        "El servidor no ofrece FTPS explícito: con él, la contraseña y los ficheros viajarían en claro.",
        "The server does not offer explicit FTPS: with it, the password and the files would travel in clear text.",
    ),
    (
        "No cambies el equipo a «Sin cifrar» si la red no es de confianza: pide al administrador que active TLS en el servidor, o prueba «FTPS implícito (puerto 990)» si lo tiene.",
        "Don't switch the host to “Unencrypted” if the network is not trusted: ask the administrator to enable TLS on the server, or try “Implicit FTPS (port 990)” if it has it.",
    ),
    (
        "El servidor ha aceptado AUTH TLS, pero la negociación TLS no ha terminado.",
        "The server accepted AUTH TLS, but the TLS negotiation did not finish.",
    ),
    (
        "Comprueba la configuración TLS del servidor (su certificado y que admita TLS 1.2 o posterior).",
        "Check the server's TLS configuration (its certificate, and that it supports TLS 1.2 or later).",
    ),
    (
        "El servidor acepta AUTH TLS (234)",
        "The server accepts AUTH TLS (234)",
    ),
    (
        "Lo firma una autoridad conocida para este nombre",
        "It is signed by a known authority for this name",
    ),
    (
        "Es la primera vez que este equipo se conecta a ese servidor FTP.",
        "This is the first time this computer connects to that FTP server.",
    ),
    (
        "Has rechazado el certificado nuevo",
        "You rejected the new certificate",
    ),
    (
        "Has rechazado el certificado nuevo del servidor.",
        "You rejected the server's new certificate.",
    ),
    (
        "Si no lo esperabas, pregunta al administrador del servidor por su huella antes de aceptarlo.",
        "If you did not expect it, ask the server's administrator for its fingerprint before accepting it.",
    ),
    (
        "Nuevo: lo has aceptado y se ha guardado",
        "New: you accepted it and it has been saved",
    ),
    (
        "Cifrado de los canales de datos",
        "Encryption of the data channels",
    ),
    (
        "El servidor no deja cifrar los canales de datos ({command}): {reply}",
        "The server does not allow encrypting the data channels ({command}): {reply}",
    ),
    (
        "Sin cifrar los canales de datos, los ficheros y los listados viajarían en claro: GodRemote no conecta así.",
        "Without encrypted data channels, files and listings would travel in clear text: GodRemote does not connect like that.",
    ),
    (
        "Revisa la configuración TLS del servidor.",
        "Check the server's TLS configuration.",
    ),
    (
        "El servidor acepta cifrar también los canales de datos (PROT P)",
        "The server accepts encrypting the data channels too (PROT P)",
    ),
    ("Funciones del servidor (FEAT)", "Server features (FEAT)"),
    (
        "El servidor solo contesta a FEAT tras entrar: se pregunta después, si se prueba la autenticación",
        "The server only answers FEAT after logging in: it is asked later, if authentication is tested",
    ),
    (
        "El servidor no contesta a FEAT ({reply}): se usarán las órdenes básicas",
        "The server does not answer FEAT ({reply}): the basic commands will be used",
    ),
    (
        "No anuncia ninguna de las que usa GodRemote",
        "It announces none of those GodRemote uses",
    ),
    ("Anuncia: {list}", "Announces: {list}"),
    (
        "Sin EPSV: los canales de datos se piden con PASV",
        "No EPSV: data channels are requested with PASV",
    ),
    (
        "Sin MLSD: el listado es el de LIST, con fechas aproximadas",
        "No MLSD: the listing is the one from LIST, with approximate dates",
    ),
    (
        "Sin MFMT ni MDTM: al sincronizar no se pueden comparar ni fijar las fechas",
        "Neither MFMT nor MDTM: when synchronizing, dates cannot be compared or set",
    ),
    (
        "Sin MFMT: al sincronizar, la fecha se fija con MDTM si el servidor lo permite",
        "No MFMT: when synchronizing, the date is set with MDTM if the server allows it",
    ),
    (
        "Sin REST STREAM: una transferencia cortada no se puede reanudar",
        "No REST STREAM: an interrupted transfer cannot be resumed",
    ),
    (
        "Sin UTF8: los nombres con acentos pueden verse mal",
        "No UTF8: names with accents may look wrong",
    ),
    (
        "El servidor no ha aceptado el usuario o la contraseña.",
        "The server did not accept the user or the password.",
    ),
    (
        "El servidor no admite la entrada anónima.",
        "The server does not allow anonymous login.",
    ),
    (
        "Quita «Anónimo» e indica un usuario, o pide al administrador que la active en el servidor.",
        "Untick “Anonymous” and enter a user, or ask the administrator to enable it on the server.",
    ),
    ("Aceptada la entrada anónima", "Anonymous login accepted"),
    (
        "Aceptada: contraseña, como «{user}»",
        "Accepted: password, as “{user}”",
    ),
    (
        "El servidor deja entrar como «{user}» sin contraseña",
        "The server lets you in as “{user}” without a password",
    ),
    (
        "El servidor no acepta ese usuario (o exige cifrar antes de entrar).",
        "The server does not accept that user (or requires encryption before logging in).",
    ),
    (
        "Comprueba el usuario. Si el equipo está «Sin cifrar», prueba «FTPS explícito (AUTH TLS)».",
        "Check the user. If the host is “Unencrypted”, try “Explicit FTPS (AUTH TLS)”.",
    ),
    (
        "El servidor no acepta el usuario: {reply}",
        "The server does not accept the user: {reply}",
    ),
    (
        "La contraseña ha viajado sin cifrar (lo aceptaste para este equipo)",
        "The password travelled unencrypted (you accepted that for this host)",
    ),
    (
        "El servidor no ha aceptado la contraseña: {reply}",
        "The server did not accept the password: {reply}",
    ),
    ("Carpeta inicial", "Initial folder"),
    (
        "El servidor dice en qué carpeta se entra (PWD)",
        "The server says which folder you land in (PWD)",
    ),
    (
        "El servidor no dice en qué carpeta se entra: {reply}",
        "The server does not say which folder you land in: {reply}",
    ),
    (
        "No se ha podido abrir el canal de datos (puerto {port}): {error}",
        "The data channel could not be opened (port {port}): {error}",
    ),
    (
        "El servidor da un puerto para los datos, pero no se puede conectar con él: un cortafuegos no deja pasar los puertos pasivos, o el servidor está detrás de un NAT mal configurado.",
        "The server gives a port for the data, but it cannot be reached: a firewall blocks the passive ports, or the server is behind a misconfigured NAT.",
    ),
    (
        "En el servidor, abre en el cortafuegos el rango de puertos pasivos (en vsftpd, pasv_min_port y pasv_max_port).",
        "On the server, open the range of passive ports in the firewall (in vsftpd, pasv_min_port and pasv_max_port).",
    ),
    (
        "La carpeta inicial está vacía",
        "The initial folder is empty",
    ),
    (
        "Cifrado, reanudando la sesión TLS del canal de control",
        "Encrypted, resuming the control channel's TLS session",
    ),
    (
        "El listado no ha terminado en {secs} s",
        "The listing did not finish within {secs} s",
    ),
    (
        "El servidor no da el listado por terminado: {reply}",
        "The server does not report the listing as finished: {reply}",
    ),
    (
        "El listado no tiene un formato que GodRemote entienda: no se verá ningún fichero",
        "The listing is not in a format GodRemote understands: no file will be shown",
    ),
    (
        "El servidor escribe el listado de LIST de una forma que GodRemote no reconoce, y no ofrece MLSD.",
        "The server writes the LIST listing in a way GodRemote does not recognize, and does not offer MLSD.",
    ),
    (
        "Comprueba el listado con otro cliente FTP; si el servidor puede ofrecer MLSD, actívalo.",
        "Check the listing with another FTP client; if the server can offer MLSD, enable it.",
    ),
    (
        "Listado de la carpeta inicial: 1 entrada",
        "Listing of the initial folder: 1 entry",
    ),
    (
        "Listado de la carpeta inicial: {n} entradas",
        "Listing of the initial folder: {n} entries",
    ),
    (
        "Solo se han leído los primeros {mib} MiB del listado",
        "Only the first {mib} MiB of the listing were read",
    ),
    (
        "Al conectar se usa MLSD, que el servidor anuncia, en lugar de LIST",
        "When connecting, MLSD (which the server announces) is used instead of LIST",
    ),
    ("EPSV: puerto {port}", "EPSV: port {port}"),
    (
        "El servidor no da un puerto de datos: {reply}",
        "The server does not give a data port: {reply}",
    ),
    (
        "El servidor no deja abrir canales de datos en modo pasivo.",
        "The server does not allow opening data channels in passive mode.",
    ),
    (
        "GodRemote solo usa el modo pasivo: actívalo en el servidor.",
        "GodRemote only uses passive mode: enable it on the server.",
    ),
    (
        "EPSV no vale ({reply}): se prueba PASV",
        "EPSV does not work ({reply}): trying PASV",
    ),
    ("PASV: puerto {port}", "PASV: port {port}"),
    (
        "PASV anuncia otra dirección ({address}): no se usa; el canal se abre con el mismo servidor, como al conectar",
        "PASV announces another address ({address}): it is not used; the channel is opened with the same server, as when connecting",
    ),
    (
        "El servidor no envía el listado: {reply}",
        "The server does not send the listing: {reply}",
    ),
    (
        "El servidor exige que el canal de datos reanude la sesión TLS del de control y no lo ha aceptado.",
        "The server requires the data channel to resume the control channel's TLS session and did not accept it.",
    ),
    (
        "En vsftpd, prueba con «require_ssl_reuse=NO»; en otros servidores, con su opción equivalente.",
        "In vsftpd, try “require_ssl_reuse=NO”; in other servers, their equivalent option.",
    ),
    (
        "No se ha podido cifrar el canal de datos.",
        "The data channel could not be encrypted.",
    ),
];
