# GodRemote

[English](README.en.md) · **Español**

Gestor de conexiones remotas escrito en Rust, al estilo de MobaXterm: un árbol
jerárquico de equipos que se ordena arrastrando (con colores, etiquetas,
favoritos, vistas guardadas y carpetas que se rellenan solas desde Ansible,
la nube o Proxmox), terminales con pestañas (SSH, Telnet, puerto serie) y
tmux integrado, que reciben el portapapeles, los enlaces y las imágenes del
servidor (OSC 52, OSC 8, sixel, kitty e iTerm2) y saltan entre órdenes
(OSC 133), explorador SFTP y FTP/FTPS (también con un servidor en cada
panel) y editor de ficheros remotos, escritorios remotos integrados (RDP y
VNC), servidor X propio para las aplicaciones gráficas remotas, túneles con
su gestor, gestor de claves, autenticación SSH con certificados, segundo
factor (TOTP) y llaves de seguridad, atajos de teclado personalizables,
snippets con atajos, vista dividida y escritura simultánea en varios
terminales, espacios de trabajo con nombre, disparadores, grabación de
sesiones e historial de órdenes, diagnóstico de conexión paso a paso, barra
de información del servidor con el detalle de cada dato, panel de estado de
los equipos de una carpeta con comprobaciones programadas, ajustes heredados
por carpeta, importación desde otras herramientas, sincronización cifrada de
la configuración entre tus equipos, carpetas de equipos compartidas con
compañeros, temas personalizables, interfaz en español y en inglés, un baúl
cifrado para las credenciales (con credenciales con nombre que comparten
varios equipos, y que también puede leerlas de KeePass o de Bitwarden) y
enlaces `ssh://` y línea de órdenes para abrirlo desde fuera.

**Descargas:** en la
[última versión publicada](https://github.com/marc-mora/GodRemote/releases/latest)
hay, para cada una de las dos ediciones, instalador y `.zip` portátil para
Windows, aplicación universal (`.dmg`, Intel y Apple Silicon) para macOS y
paquete `.deb` y `.tar.gz` para Linux (Ubuntu 22.04, Debian 12, Fedora 36 o una
más nueva: hace falta glibc 2.35), con sus sumas en `SHA256SUMS.txt`. Los
ejecutables no llevan la firma de un certificado de desarrollador: Windows y
macOS avisan la primera vez (véase [cómo abrirlos](#ejecutables-sin-firmar)).
Desde la 0.16, la edición completa [se actualiza sola](#actualizarse-solo).
GodRemote es software libre, bajo la [GPL versión 3 o posterior](#licencia).

![Terminal SSH](docs/terminal.png)
![Barra de información del servidor y fondo del terminal](docs/barra-y-fondo.png)
![Vista dividida con difusión](docs/vista-dividida.png)
![Escribir en varios terminales a la vez](docs/difusion.png)
![Pestañas con nombre propio y aviso de actividad, palabras y direcciones IP y MAC resaltadas, y un enlace a localhost que se abre por su servidor](docs/pestanas-y-enlaces.png)
![Gestor de túneles](docs/tuneles.png)
![Paleta de órdenes](docs/paleta.png)
![Confirmación al pegar varias líneas y color de la carpeta](docs/protecciones.png)
![Una orden en varios equipos](docs/varios-equipos.png)
![Panel de estado de una carpeta, con alertas](docs/panel-estado.png)
![Visor del baúl](docs/baul.png)
![Sincronizar carpetas por SFTP](docs/sftp-sincronizar.png)
![Servidor X integrado](docs/servidor-x.png)
![Snippets con atajos de teclado](docs/snippets.png)
![Escritorio remoto integrado](docs/escritorio.png)
![Temas](docs/temas.png)
![Tema según el sistema](docs/tema-automatico.png)
![Ajustes](docs/ajustes.png)

## Qué hace

| Área | Funcionalidad |
|------|---------------|
| **Equipos** | Árbol de carpetas y subcarpetas, búsqueda (también por `#etiqueta` y en las notas), mover (también arrastrando), duplicar, renombrar y eliminar. Colores en carpetas y equipos, y marcas del protocolo y de los equipos que conectan por salto. Etiquetas, favoritos, últimas conexiones y vistas guardadas: carpetas virtuales que se rellenan solas con los equipos que cumplen una búsqueda. Conexión rápida `usuario@host[:puerto]`, que acepta también una orden `ssh` pegada entera, y conexiones temporales que conectan sin guardar el equipo. Wake-on-LAN para encender un equipo apagado. Crear muchos equipos de golpe pegando una lista o un CSV, con vista previa antes de crear nada, y copiar un equipo como orden `ssh` (sin contraseñas) para pasársela a alguien. Las notas de cada equipo se leen al pasar el ratón y desde su pestaña. |
| **Carpetas con valores** | Una carpeta puede dar a sus equipos el usuario, la autenticación, los saltos, las etiquetas, tmux, el keepalive, el permiso para los algoritmos SSH antiguos, el color, el fondo del terminal y la barra de información. |
| **Carpetas de inventario** | Carpetas cuyos equipos salen de un inventario de Ansible, de AWS, Azure o Google Cloud (con su herramienta oficial) o de un nodo Proxmox, y se actualizan solas. No ejecutan nada del inventario. |
| **Importar y copiar** | Importa equipos de `~/.ssh/config`, PuTTY y MobaXterm. Copia de seguridad de toda la configuración en un solo fichero. |
| **Sincronización** | La configuración (equipos, vistas, snippets, túneles, espacios de trabajo, temas, ajustes y el baúl) se mantiene igual en todos tus equipos a través de una carpeta que ya repliques (Dropbox, Syncthing, una unidad de red…), en un único fichero cifrado. Fusión elemento a elemento; los cambios que chocan se preguntan. |
| **Carpetas compartidas** | Publica una carpeta de equipos en un fichero cifrado para tus compañeros (sin contraseñas ni órdenes) o suscríbete a la de otro: aparece en el árbol, de solo lectura, y se actualiza sola. |
| **SSH** | Terminal integrado (xterm-256color, historial de 10 000 líneas, selección de palabras y líneas con doble y triple clic que desplaza el historial al arrastrar fuera, copiar/pegar también con `Ctrl+Mayús+C/V` o el botón derecho, ratón para `htop`, `mc`, `vim`…). Keepalive configurable, por equipo o por carpeta. |
| **Switches y routers antiguos** | Una casilla por equipo o por carpeta, apagada de fábrica, permite los algoritmos SSH que ya no son seguros y son lo único que hablan. Se añaden detrás de los de siempre, y la pestaña que los usa lo dice. Solo en la edición completa. |
| **Autenticación SSH** | Contraseña, keyboard-interactive (PAM, códigos OTP), clave privada (OpenSSH, PEM, PuTTY `.ppk`), certificados OpenSSH, agente SSH (el de OpenSSH, en Windows Pageant, o el de un gestor de contraseñas como Bitwarden o 1Password) y llaves de seguridad FIDO2 a través del agente. El código del segundo factor (TOTP) puede rellenarse solo al conectar. |
| **Saltos (bastiones)** | Cada equipo tiene su lista ordenada de saltos SSH, como `ProxyJump a,b,c`. Vale para SSH, SFTP, Telnet, VNC y RDP integrado. |
| **Túneles** | Reenvío local (`-L`), remoto (`-R`) y dinámico SOCKS5 (`-D`). Ligados a una sesión (se abren con su terminal y se cierran con la última de sus consolas) o guardados en el **gestor de túneles**, que los inicia y los detiene sin abrir un terminal. |
| **Navegador** | **🌐 Navegador** abre el navegador que ya tengas instalado (Chromium, Chrome, Edge, Brave) con todo su tráfico saliendo por la conexión SSH del equipo elegido, con un perfil propio de ese equipo. En esa ventana `localhost` es el del servidor: escribes la dirección y el puerto que quieras (`localhost:8006` para un Proxmox) sin configurar nada. Las direcciones de `localhost` que escribe el servidor en el terminal se abren ahí con un clic. |
| **X11** | Servidor X propio, escrito en Rust e integrado: las aplicaciones gráficas remotas (clásicas, GTK 3, GTK 4, Qt 5, Tk, Motif, Java) se ven en una pestaña sin instalar VcXsrv, Xming ni XQuartz, con sus ventanas (mover, redimensionar, minimizar, maximizar) y el puntero que pide cada aplicación; de forma experimental, cada una en su propia ventana del sistema. También puede usarse el servidor X del sistema. Reenvío por SSH con cookie de autenticación. |
| **Agente y proxy** | Reenvío del agente SSH a un equipo (como `ssh -A`) y salida a través de un proxy HTTP o SOCKS5 de empresa. |
| **Verificación de host** | Usa `~/.ssh/known_hosts`, compartido con OpenSSH. Pregunta la primera vez. Si la clave del servidor cambia, para la conexión y te enseña la huella guardada y la recibida para que decidas (véase «Cuando un servidor cambia de clave»). |
| **Terminal** | Búsqueda en pantalla e historial, registro de la sesión en un fichero, reconexión automática si se cae la red (también con la ventana minimizada) y reapertura de las pestañas al arrancar. Enlaces que se abren con un clic (también los de texto propio, OSC 8; si el texto aparenta otra dirección, pregunta antes) y texto resaltado con tus reglas: palabras (errores en rojo, avisos en amarillo…), direcciones IP y MAC y expresiones regulares, cada una del color que quieras. Los programas del servidor pueden copiar al portapapeles (OSC 52), nunca leerlo. Si la shell marca sus órdenes (OSC 133), se salta de una a otra, se copia su salida y una marca en el margen dice cómo terminó cada una. Imágenes dentro del terminal con sixel, kitty e iTerm2 (chafa, img2sixel, timg…), también dentro de tmux. **🗗 Otra consola** en el mismo equipo y en la misma carpeta sin volver a entrar, **⬆ Elevar a root** por la sesión que ya está abierta, ficheros que se suben soltándolos sobre la pestaña del terminal, y `Ctrl+Mayús+Z` para reabrir la última pestaña cerrada. |
| **Contenedores** | Docker, Podman y Kubernetes de un equipo (por SSH) o de este: listar, entrar con una shell en una pestaña, seguir el registro y arrancar, parar o reiniciar. |
| **tmux** | Si el servidor tiene tmux, al conectar se elige o se crea la sesión, y tras un corte se vuelve a ella con lo que tuviera en marcha. |
| **Disparadores, grabación e historial** | Reglas que avisan —o, si se pide expresamente, contestan— cuando en la salida de un terminal aparece un texto, y aviso cuando termina una orden larga en una pestaña que no estás mirando. Grabación de la sesión con sus tiempos (asciicast, `.cast`) y reproductor integrado. Historial de las órdenes ejecutadas en cada equipo, con buscador. |
| **Pestañas** | Se reordenan arrastrando, se renombran con doble clic, llevan el color de su carpeta (producción en rojo) y avisan cuando hay salida nueva (o suena la campana) en una que no estás mirando. Si no caben, se desplazan con la rueda o con flechas, y una lista las enseña todas. Barra de título integrada en la de GodRemote (de fábrica en Windows). |
| **Paleta de órdenes y atajos** | `Ctrl+Mayús+P` y escribir: salta a un equipo, una pestaña, un snippet, un túnel o una acción. Atajos para cambiar, abrir y cerrar pestañas, abrir otra consola, buscar, copiar y pegar, que se cambian en los ajustes. |
| **Abrir desde fuera** | Enlaces `ssh://`, `sftp://`, `rdp://`, `vnc://` y `telnet://` (con confirmación) y línea de órdenes (`godremote ssh ana@servidor`), en la ventana que ya esté abierta. |
| **Protecciones** | Pregunta antes de pegar varias líneas y antes de cerrar pestañas (o la aplicación) con sesiones conectadas o con ficheros editados sin subir. |
| **Diagnóstico de conexión** | Cuando un equipo no conecta, recorre la conexión paso a paso (DNS, TCP, proxy, saltos, saludo, algoritmos, clave del servidor y, si se pide, la autenticación) y dice dónde falla y qué probar. El informe no lleva secretos y puede ocultar nombres y direcciones. |
| **Automatización** | Órdenes que se envían solas al conectar a un equipo, y ejecutar una orden en todos los equipos de una carpeta recogiendo la salida y el código de cada uno, con las salidas iguales agrupadas y las diferencias a la vista. |
| **Conectar con todos** | Todos los equipos de una carpeta, de una vista guardada, de un inventario o de una carpeta compartida, de una vez: una lista con casillas, de cuatro en cuatro, si quieres en mosaico y escribiendo en todos a la vez. Se puede parar, y al final un solo aviso dice cuáles no han entrado. |
| **Vista dividida** | Varios terminales a la vez en mosaico, combinable con la difusión. |
| **Panel de actividad** | Una sola lista con todo lo que corre de fondo —transferencias, túneles, ficheros seguidos y vigilados, copias programadas, el panel de estado, los navegadores, la orden en varios equipos, «Conectar con todos» y la descarga de una versión nueva—, lo que falló y poder pararlo e ir a donde está, con un contador en la barra de estado. |
| **Modo presentación** | Un interruptor que tapa en toda la interfaz los nombres de los equipos, los usuarios, las carpetas y las direcciones, dejándolos como «equipo-1», y no enseña las etiquetas ni las notas, para compartir la pantalla o grabar un vídeo. Conectar sigue usando los datos de verdad. |
| **Espacios de trabajo** | Conjuntos de pestañas con nombre, con su vista dividida y, si se quiere, los túneles del gestor y el panel de estado, que se abren de golpe desde el menú, la paleta o la línea de órdenes. |
| **SFTP** | Dos paneles (local / remoto), subida y descarga recursivas con progreso y cancelación, crear carpeta, renombrar y eliminar. Seleccionar varios arrastrando el ratón o con Mayús+clic, elevación con sudo, el detalle de cada error, arrastrar y soltar desde el sistema, permisos (`chmod`), reanudar transferencias a medias y sincronizar carpetas con un plan previo. Otro servidor en el panel izquierdo para copiar de uno a otro (con botones, con el menú o arrastrando), ordenar y filtrar las listas, comparar carpetas (también por contenido) y marcadores. Soltar algo encima de una carpeta del otro panel lo deja dentro de ella. Seguir un fichero del servidor (como `tail -F`, pero sin perder el sitio al reconectar), comparar dos ficheros línea a línea y copiar de uno al otro, y copias programadas de carpetas cada tantos minutos. Se puede abrir sobre la conexión SSH de un terminal, seguir su carpeta, abrir un terminal en la que se ve, copiar rutas y editar ficheros remotos con el editor local o en una pestaña propia. Con el modo sudo encendido, lo que se edita ahí, se sigue o se compara va también como root, con una marca a la vista. Si se corta la conexión, vuelve sola a la misma carpeta y sube lo que se haya guardado entre tanto. Fechas en hora local. |
| **FTP y FTPS** | Solo en la edición completa. El mismo explorador de dos paneles que SFTP, con FTPS explícito o implícito (o sin cifrar, con aviso), certificado comprobado, reanudar, permisos, sincronizar y comparar carpetas y copiar entre servidores, también a través de saltos SSH y del proxy de salida. |
| **Editor remoto** | Edita un fichero del servidor (de hasta 4 MB) en una pestaña: resaltado sencillo, buscar y reemplazar, ir a línea. Guarda sin estropear dueño, permisos ni finales de línea, y avisa si el fichero cambió en el servidor. Desde un explorador con sudo, también ficheros de root. |
| **RDP** | Cliente integrado en una pestaña, con el escritorio ajustado al tamaño de la pestaña sin reconectar, la distribución de teclado de este equipo, ficheros por el portapapeles, sonido y un botón **Teclear** para donde no se puede pegar; o el cliente externo del sistema (FreeRDP / `mstsc`). |
| **VNC** | Cliente integrado (RFB 3.3–3.8; Raw, CopyRect, Hextile, ZRLE; contraseña VNC), con un botón **Teclear** para donde no se puede pegar. |
| **Telnet y serie** | Terminales para Telnet y para puertos serie (`COM3`, `/dev/ttyUSB0`…). |
| **Snippets** | Textos y órdenes con nombre que se envían al terminal desde el menú o con un atajo de teclado propio (`Ctrl+Alt+D`, `F6`…). Se escriben a mano o se graban tecleando, y admiten variables (`{{host}}`, `{{?Pregunta}}`). |
| **Difusión** | Lo que escribes en un terminal se envía a la vez a todos los terminales abiertos o solo a los que elijas. |
| **Barra de información** | Bajo cada terminal SSH: nombre del servidor, sistema, tiempo encendido, CPU, memoria, disco, red… Se elige qué se muestra, en qué orden y cada cuánto se actualiza, para todos o para cada equipo o carpeta, y lo que pasa del umbral sale resumido al final, a la derecha, con los dos más graves y un «+N» («⚠ /home:95% /:80% +2»). Al pulsar un dato se abre su detalle: todos los discos, los procesos que más gastan, gráficas de CPU, memoria y red, usuarios conectados y la ficha del sistema. |
| **Panel de estado** | Todos los equipos SSH de una carpeta a la vez: conexión, latencia, CPU, carga, memoria, disco más lleno, tiempo encendido y minigráfica de tendencia; alertas por umbrales con historial. Comprobaciones programadas propias (una orden y cuándo se da por buena), también con la ventana cerrada. |
| **Temas** | Claro u oscuro según el sistema operativo, y cambia con él. Cinco temas integrados (el claro, con el contraste medido) y editor en vivo de colores, tipos y tamaños de letra, interlineados, separaciones y bordes. Importar y exportar en JSON. |
| **Fondo del terminal** | Un texto, un dibujo ASCII o una imagen detrás del texto, con la opacidad que se quiera. Por tema o por equipo. |
| **Claves** | Lista las claves de `~/.ssh` y las propias, con sus certificados, y lo que hay cargado en el agente; genera pares Ed25519 / ECDSA (con passphrase opcional), importa claves y copia la pública. |
| **Credenciales** | Baúl cifrado con contraseña maestra (Argon2id + XChaCha20-Poly1305). Las contraseñas solo se guardan tras una autenticación correcta. Credenciales con nombre que usan a la vez varios equipos y carpetas, y que se pueden crear a partir de la contraseña ya guardada de otro equipo. Se bloquea solo tras un rato sin actividad (o solo al cerrar GodRemote) y tiene un visor para revisar y borrar lo guardado. Se puede desbloquear con Windows Hello (huella, cara o PIN), con el llavero del escritorio en Linux o, de forma experimental, con Touch ID. Una credencial puede guardar el texto de una **clave privada** pegada, en vez de un fichero en el disco, y usarla varios equipos. |
| **KeePass** | La contraseña, el usuario y el TOTP de un equipo pueden salir de una entrada de una base KeePass (`.kdbx`). GodRemote solo la lee. |
| **Bitwarden** | Lo mismo desde una entrada de Bitwarden (o de un servidor propio, como Vaultwarden), con su herramienta oficial `bw`. La contraseña maestra se pide al conectar y no se guarda. |
| **Perfiles de red** | Perfiles con nombre (oficina, casa, VPN) que guardan en bloque el proxy de salida, los saltos por defecto y el agente SSH, y se cambian en un clic desde la barra de estado. La ficha del equipo manda siempre sobre el perfil. Opcionalmente eligen el suyo mirando la configuración de la máquina (sufijos DNS, red inalámbrica), sin explorar la red. |
| **Ficheros vigilados** | Mira cada cierto tiempo un fichero de un servidor y avisa si cambia (fecha, tamaño y suma SHA-256), con la comparación contra la última copia conocida. Solo por SFTP, sin ejecutar nada en el servidor. |
| **Avisos del escritorio** | El escritorio enseña una notificación cuando termina una orden larga, salta un disparador, falla una comprobación, acaba una transferencia o se pierde una conexión, aunque GodRemote esté minimizado. Al pulsarla se abre la pestaña que la provocó. Se elige de qué avisar, o se apagan. |
| **Informes de fallo** | Si GodRemote se cierra solo deja un informe en tu equipo (fecha, versión, sistema y traza), que no se envía a ninguna parte, y al volver a abrir lo dice. |
| **Idioma** | Español o inglés: el del sistema operativo, o el que elijas en los ajustes. |
| **Terminal local** | Con la shell que elijas: PowerShell, cmd, WSL o Git Bash en Windows; bash, zsh, fish… en Linux y macOS. |
| **Versión nueva** | En la edición completa, GodRemote se mantiene al día solo: mira como mucho una vez al día si hay una versión nueva, la descarga, comprueba su firma y la instala cuando lo cierras. Nunca se cierra ni se reinicia por su cuenta, y se puede dejar solo el aviso o apagarlo todo. **⚙ Ajustes → Acerca de** enseña la versión, la edición y la licencia. |
| **Novedades** | La primera vez que abres cada versión, una pestaña cuenta lo que trae: por grupos, con una o dos frases por mejora y dónde está. Se vuelve a ver desde **⚙ Ajustes → Acerca de** o con «Novedades» en la paleta. |

## Compilar y ejecutar

Hace falta Rust 1.95 o posterior, un compilador de C, CMake y NASM (los usan
las librerías criptográficas).

```bash
cargo run --release
```

En Linux se necesitan además las librerías de escritorio habituales. En
Debian/Ubuntu:

```bash
sudo apt install build-essential cmake libxkbcommon-x11-0 libgl1 libegl1
```

La edición completa necesita además ALSA para el sonido del RDP integrado
(`sudo apt install pkg-config libasound2-dev`).

### Compilación y pruebas automáticas

Cada cambio que se sube pasa por GitHub Actions (`.github/workflows/ci.yml`):

- **Linux**: formato, todas las pruebas de las dos ediciones —incluidas las
  que necesitan servidores reales (`sshd`, `telnetd`, `x11vnc`, FreeRDP,
  vsftpd, un Vaultwarden con `bw`, chafa e img2sixel, clientes X)— y
  `clippy` sin avisos.
- **Windows y macOS**: compilación nativa y las pruebas que no dependen de
  servidores de Unix.
- **En Windows**, además, el cliente RDP integrado contra el Escritorio
  remoto del propio Windows Server del CI (`tests/rdp_windows.rs`): NLA,
  certificado, escritorio, ratón y teclado, cambio de tamaño en caliente,
  contraseña incorrecta, una sesión con sonido y cierre limpio (y, como
  extras, la subida de ficheros, el teclado español y **Teclear** con tildes,
  ñ y €). Si el servidor no se puede preparar, la prueba se omite con un
  aviso; si estaba listo y el cliente falla, la ejecución sale en rojo, con
  capturas de cada fase como artefacto.
- **En los tres**, la aplicación de verdad: se abre, pinta su ventana, guarda
  una captura (queda como artefacto de la ejecución) y se cierra. Es lo que
  hace `GODREMOTE_CAPTURA=fichero.png godremote`, y el código de salida dice
  si la ventana llegó a pintarse.
- **Clave de las actualizaciones**: se firma un fichero de prueba con la clave
  privada y se comprueba que la pública del repositorio lo da por bueno. Si
  dejan de ser pareja, se sabe ese día y no el de publicar (véase «La clave de
  las actualizaciones»).

### Publicar una versión

Se crea la etiqueta `vX.Y.Z`, la misma versión que dice `Cargo.toml`: con
`git` o desde la web (*Releases → Draft a new release*, escribiendo la
etiqueta nueva y publicando). Además de pasar las pruebas, el CI:

1. compila, sin esperar a que acaben, los ejecutables nativos de las dos
   ediciones para Windows, Linux y macOS, y comprueba que arrancan;
2. hace los paquetes con `empaquetado/empaquetar.sh` (sirve igual a mano):
   `.tar.gz` y `.deb` en Linux —compilado en una Ubuntu antigua para que valga
   en más distribuciones—, `.tar.gz` y `.dmg` con la aplicación universal en
   macOS, y `.zip` e instalador por usuario (Inno Setup, sin permisos de
   administrador) en Windows;
3. los prueba con `empaquetado/probar.sh`: instala el `.deb` y lo abre; monta
   el `.dmg`, copia la aplicación, comprueba su firma y la abre; y en Windows
   instala en silencio, abre lo instalado, comprueba que con una ventana
   abierta el instalador espera sin tocar nada y actualiza encima;
4. si los paquetes y las pruebas de los tres sistemas han salido bien, añade
   los paquetes a la versión recién creada, con sus sumas en `SHA256SUMS.txt`
   (o crea la **Release**, si la etiqueta se empujó con `git`); si algo ha
   fallado, no publica ninguno. Si se queda a medias, **Re-run failed jobs**
   sube solo lo que falte: un paquete ya publicado no se sustituye y, si es
   distinto, el paso falla y dice cuál es. Si existe
   `docs/versiones/vX.Y.Z.md`, hace de notas de la versión;
5. y, lo último, sube `actualizacion.json` y su firma,
   `actualizacion.json.sig`: lo que buscan las copias ya instaladas para
   [actualizarse solas](#actualizarse-solo).

Cada versión lleva además sus novedades dentro del programa:
`docs/novedades/X.Y.Z.es.md` y `docs/novedades/X.Y.Z.en.md`, dadas de alta en
`RELEASES` (`src/whats_new.rs`). Sin las de la versión de `Cargo.toml` fallan
las pruebas. Cómo se escriben está al principio de `src/whats_new/notes.rs`.

Los paquetes se pueden pedir también sin publicar una versión: a mano desde la
pestaña *Actions*, o poniendo `[ejecutables]` en el mensaje de un commit. Se
descargan como artefactos de la ejecución. Sirve además de ensayo de la firma:
se hace y se comprueba, pero no se publica nada.

#### La clave de las actualizaciones

GodRemote solo instala por su cuenta lo que esté firmado con una de las claves
de `empaquetado/claves-actualizacion.pub`, que lleva dentro desde que se
compila. El par de claves se hace una sola vez:

1. Se crea:

   ```bash
   ssh-keygen -t ed25519 -N "" -C "GodRemote" -f godremote-actualizaciones
   ```

   En el PowerShell que trae Windows no valen las comillas vacías: se quita
   `-N ""` y se pulsa Intro las dos veces que pide una contraseña. (Tiene que
   ir sin contraseña: el CI no podría escribirla.)
2. La privada, `godremote-actualizaciones`, se pega entera, con las líneas
   `BEGIN` y `END`, en un secreto del repositorio que se llame
   `CLAVE_ACTUALIZACIONES` (*Settings → Secrets and variables → Actions → New
   repository secret*). Solo la reciben dos trabajos del CI: «Clave de las
   actualizaciones», que en cada subida comprueba que hace pareja con la
   pública, y «Firmar la actualización», al publicar.
3. La pública, la línea de `godremote-actualizaciones.pub`, se añade al final
   de `empaquetado/claves-actualizacion.pub` **antes** de crear la versión:
   las copias instaladas comprueban con las claves que llevaban al compilarse.
4. La privada se guarda además en un sitio seguro (un gestor de contraseñas) y
   se borra del disco: GitHub no la vuelve a enseñar.

Qué pasa si…

- **Falta el secreto o no hay ninguna clave pública**: la versión se publica
  igual, con un aviso en el resumen de la ejecución. Las copias instaladas
  avisan de ella, pero hay que instalarla a mano.
- **La clave no es la que toca** (otra, a medias, con contraseña): «Clave de
  las actualizaciones» sale en rojo, con el motivo, en cuanto se sube algo. Si
  aun así se publica una versión, los paquetes salen y lo que falla es «Firmar
  la actualización»: se corrige el secreto y se repite con **Re-run failed
  jobs**.
- **Se quiere cambiar de clave**: la pública nueva se añade debajo de la que
  hay y se publica una versión firmada todavía con la vieja. Para la siguiente
  se cambia el secreto por la nueva, y ya se puede quitar la pública vieja.
  Quien se salte la versión de en medio tiene que instalar una a mano.
- **Se pierde la privada**: se crea otra y se cambian el secreto y la pública.
  Las copias instaladas no aceptan la firma nueva: avisan de la versión, y esa
  vez hay que instalarla a mano. Para no llegar ahí se puede añadir, desde el
  principio, la pública de una segunda clave guardada aparte.
- **La consigue otra persona**: se cambia cuanto antes, como arriba, con dos
  versiones seguidas; en la segunda ya no está la pública vieja.

### Con qué se pinta la ventana

En Linux y macOS, con OpenGL. En **Windows, con DirectX 12**: funciona
también donde no hay controlador de OpenGL (máquinas virtuales, servidores
sin tarjeta gráfica, algunas sesiones de escritorio remoto), porque DirectX
trae un modo por software. Si DirectX no arranca se prueba OpenGL, y si
ninguno sirve un cuadro de diálogo dice por qué. La variable de entorno
`GODREMOTE_RENDER` (`directx` u `opengl`) elige uno a mano.

### Ejecutable de Windows desde Linux

Con `mingw-w64` y `nasm` instalados:

```bash
rustup target add x86_64-pc-windows-gnu
```

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

El resultado es un único `godremote.exe` que solo depende de DLL del sistema.

### Dos ediciones: completa y «SSH reforzada»

El cliente RDP integrado depende de IronRDP, cuyas dependencias fijan una
versión preliminar de `rsa` que impide a Cargo elegir la última versión de
la librería SSH (russh). Eso se decide al compilar, así que hay dos
ediciones del mismo código:

| Edición | RDP integrado | FTP y FTPS | Algoritmos SSH antiguos | Librería SSH | Cómo se compila |
|---------|---------------|------------|-------------------------|--------------|-----------------|
| **Completa** (`godremote`) | Sí | Sí | Con permiso, equipo a equipo | russh 0.65.1 | `cargo build --release` |
| **SSH reforzada** (`godremote-reforzado`) | No (RDP con el cliente externo) | No | No | russh 0.65.4 | `cargo build --release --manifest-path reforzado/Cargo.toml --target-dir target` |

La reforzada no incluye TLS, y por eso tampoco FTP: lee los equipos FTP y deja
editarlos (se guardan tal cual), pero no conecta con ellos. Por lo mismo no se
actualiza sola: ni pregunta si hay versiones nuevas ni las descarga. Tampoco
lleva los algoritmos SSH antiguos: conserva el permiso de cada equipo, pero no
lo usa, y al fallar la conexión lo dice (véase «Switches y routers antiguos»).

Las dos se descargan ya compiladas, para Windows, Linux y macOS, de la
[página de versiones](https://github.com/marc-mora/GodRemote/releases)
(`GodRemote-…` es la completa y `GodRemote-ssh-reforzado-…` la SSH
reforzada). Usan la misma carpeta de configuración, así que se puede pasar
de una a otra.

A la 0.65.1 le faltan varios endurecimientos frente a servidores SSH
maliciosos publicados entre la 0.65.2 y la 0.65.4. Si no usas el RDP integrado
ni FTP ni tienes equipos que solo hablen algoritmos SSH antiguos, o te
conectas a servidores en los que no confías del todo, usa la edición
reforzada. **⚙ Ajustes → Acerca de** dice qué edición y qué versión de la
librería estás usando, y **Escritorio remoto y X11**, también; en la completa,
además, permite desactivar el RDP integrado para que RDP se abra siempre con
el cliente externo (eso cambia el cliente, no la librería).

`reforzado/` tiene su propio `Cargo.toml` y `Cargo.lock` porque un
`Cargo.lock` incluye también las dependencias opcionales; una prueba
comprueba que las dos listas de dependencias no se separan. Cuando IronRDP
deje de fijar esa versión bastará `cargo update -p russh` y sobrará la
segunda edición.

## Uso

- **➕ Sesión** crea un equipo; **📁 Carpeta** crea una carpeta dentro de la
  seleccionada (su flecha ofrece también la carpeta de inventario).
- **Doble clic** sobre un equipo conecta. **Clic derecho** ofrece editar,
  duplicar, mover, eliminar, el color y las formas alternativas de abrirlo.
  Los equipos y las carpetas también se mueven arrastrándolos (véase
  «Árbol: arrastrar, colores y marcas»).
- En el terminal:
  - `Ctrl+C` copia si hay texto seleccionado y, si no, envía la interrupción.
    `Ctrl+Mayús+C` (o `Ctrl+Insert`) copia lo seleccionado y, si no hay nada
    seleccionado, no envía nada.
  - `Ctrl+V`, `Ctrl+Mayús+V` y `Mayús+Insert` pegan, con el aviso de pegado
    de varias líneas.
  - En macOS, `Cmd+C` y `Cmd+V` en lugar de `Ctrl+C` y `Ctrl+V`.
  - Tras usar un botón o un menú de las barras (**A+**, **🎬 Grabar**,
    **📡 Difusión**…), el teclado vuelve solo al terminal, salvo que se haya
    abierto algo donde escribir. Con un menú abierto no llega nada a la
    shell, tampoco el `Esc` que lo cierra.
  - **Doble clic** selecciona una palabra: una ruta, `usuario@servidor:/ruta`,
    una IP o una dirección web salen enteras. **Triple clic** selecciona la
    línea entera, aunque esté partida en varias filas. Si se arrastra
    después, la selección crece de palabra en palabra o de línea en línea.
  - `Mayús+RePág/AvPág` o la rueda recorren el historial.
  - **Seleccionar desplazando el historial**: al arrastrar por encima de la
    primera fila o por debajo de la última, el historial se desplaza solo y
    la selección se amplía. Va más deprisa cuanto más lejos esté el ratón, y
    sigue aunque el ratón se quede quieto fuera de la ventana. Hacia abajo
    llega hasta el final.
  - La selección va unida a su texto: la rueda, `Mayús+RePág/AvPág`, buscar
    o la salida nueva ya no la borran. Con la rueda a media selección se
    puede seguir arrastrando para ampliarla.
  - `Mayús+clic` amplía la selección hasta el punto pulsado (de palabra en
    palabra o de línea en línea si empezó con doble o triple clic).
  - Copiar da todo lo seleccionado, aunque parte no se vea.
  - **El texto no se mueve al seleccionar**: la rejilla del terminal cae en
    un número entero de píxeles de la pantalla y cada letra se dibuja
    siempre en la misma columna, esté seleccionada o no. Lo mismo vale para el
    resaltado, los enlaces, las coincidencias de la búsqueda y el reproductor
    de grabaciones, que comparten el pintado. De paso las columnas quedan
    repartidas por igual (antes unas eran un píxel más anchas que otras).
  - En un programa a pantalla completa (less, vim…) no hay historial, así
    que la pantalla no se desplaza sola.
  - En un terminal SSH conectado, el menú del botón derecho ofrece **🗗 Otra
    consola aquí** (véase «Otra consola en el mismo equipo») y **📂 Abrir
    SFTP** (también en las ventanas desacopladas).
  - **Zoom**: los botones **A+** y **A−** de la barra del terminal, y
    **Ctrl + rueda** sobre él, cambian el tamaño de letra de esa pestaña.
    Al cambiarlo sale un momento el porcentaje («Zoom 110 %») y, mientras
    no esté al 100 %, un botón con él lo devuelve al tamaño del tema.
  - Con un programa remoto que usa el ratón (vim, nano, mc, htop), el clic
    derecho es suyo: con **Mayús + clic derecho** sale el menú del
    terminal, y al pulsar el botón derecho sin Mayús se recuerda.
  - Cuando una aplicación remota usa el ratón, `Mayús` devuelve el ratón a
    la selección local, también para el doble clic. Lo seleccionado así
    sigue seleccionado al soltar `Mayús`, hasta que se pulse en la
    aplicación.
  - Los atajos, el botón derecho y la selección se ajustan en **⚙ Ajustes →
    Teclado y ratón** (véase «Paleta de órdenes y atajos»).
- En las pestañas: **arrastra** una para cambiarla de sitio, **doble clic**
  para renombrarla (Intro guarda, Escape cancela), clic central para
  cerrarla y **clic derecho** para duplicarla, llevarla al principio o al
  final y cerrar las demás o las de su derecha. El nombre que le pongas se
  conserva al reabrir las pestañas. En una pestaña de terminal SSH, el clic
  derecho ofrece también **🗗 Otra consola aquí** (otra pestaña por la misma
  conexión; **Duplicar** abre una aparte) y **📂 Abrir SFTP**, como el botón
  **📂 SFTP**: si la conexión sigue viva la reutiliza y sigue la carpeta del
  terminal; si no, abre una nueva. Y **🔄 Reconectar**, que cierra la conexión
  de esa pestaña y la vuelve a abrir en ella, sin perder su sitio, su nombre
  ni su color (un explorador vuelve a las mismas carpetas): sale en los
  terminales de un equipo, los exploradores SFTP y FTP, los escritorios
  remotos y los ficheros de un servidor que se siguen, y pregunta antes si la
  sesión sigue viva.
- En SFTP: doble clic entra en una carpeta o transfiere un fichero;
  `Ctrl+clic` selecciona varios; arrastrar lo seleccionado al otro panel lo
  lleva allí; el clic derecho ofrece **💻 Abrir terminal aquí** (en el
  servidor) y **📋 Copiar la ruta**.
- En un escritorio remoto: el teclado y el ratón van al equipo remoto mientras
  la pestaña tiene el foco.
  - `Ctrl+V` envía antes el portapapeles local y espera, como mucho un
    segundo, a que el equipo remoto lo tenga. Si en el portapapeles local no
    hay texto (ficheros copiados, una imagen), `Ctrl+V` llega igualmente al
    remoto.
  - Los botones **Ctrl+Alt+Supr** y **⊞ Win** de la cabecera envían esas
    teclas, que el sistema local no deja capturar. En RDP, **Ctrl+Alt+Fin**
    también envía Ctrl+Alt+Supr, como en el cliente de Windows.
  - El botón **Teclear** escribe el portapapeles o la contraseña del equipo
    donde no se puede pegar (véase «Teclear donde no se puede pegar»).

### Teclear donde no se puede pegar

En la pantalla de inicio de sesión, en la de bloqueo o en la consola de una
máquina virtual no se puede pegar. El botón **Teclear** de la cabecera de un
escritorio VNC o RDP (con el cliente integrado) lo escribe por ti, tecla a
tecla:

- **El portapapeles**: el texto que haya en el portapapeles de este equipo
  (un escritorio remoto que no tenga nada copiado no lo borra). Con más de 200
  caracteres, o con varias líneas, pregunta antes: enseña el principio, dice
  cuánto se tarda (unos 40 caracteres por segundo) y avisa de que en cada
  salto de línea se pulsa Intro. Como mucho teclea 5000 caracteres de una vez.
- **La contraseña de este equipo**: la del baúl (la suya o la de su
  credencial) o la que escribiste al abrir una conexión temporal. Solo sale si
  la hay; con el baúl bloqueado se ofrece, y al elegirla se pide
  desbloquearlo. Antes, pon el cursor en el campo de la contraseña. No se
  enseña, ni cuánto mide.

Al acabar no pulsa Intro: eso lo haces tú. Mientras teclea, la cabecera dice
por dónde va y nada de lo que hagas con el teclado o el ratón llega al equipo
remoto. Se para con **Escape**, con **⏹ Parar** o al cambiar de pestaña, y
nunca deja una tecla pulsada.

En RDP cada carácter va con su tecla en la distribución anunciada (**⌨ ES**)
y, si no la tiene (las vocales con tilde, por ejemplo), como carácter Unicode.
En VNC va con su código y, si en un teclado estadounidense lleva Mayús, con
ella.

### Conexión rápida y conexiones temporales

La caja de **conexión rápida** acepta `usuario@host[:puerto]`, un enlace
`ssh://…` y también **una orden `ssh` pegada entera**:
`ssh -p 2222 -i ~/.ssh/clave ana@equipo`. Se entienden `-p`, `-i`, `-l`, `-J`
y `-o Port=`, `-o User=`, `-o IdentityFile=` y `-o ProxyJump=`, y la ficha
queda ya configurada (con el método «clave privada» si lleva `-i`).

- **La orden nunca se ejecuta: solo se lee.** Las palabras se parten como lo
  haría una shell con las comillas y la barra invertida, pero no se sustituye
  nada, y se deja de leer en el primer `;`, `&&`, `|`, `` ` ``, `$(…)`,
  redirección, salto de línea o comentario que haya fuera de comillas.
- **Lo que no se entiende se pasa por alto diciéndolo** en la barra de estado,
  en vez de fallar o —peor— de conectar a otro sitio: opciones desconocidas,
  opciones que GodRemote no usa, una orden para ejecutar en el equipo, un
  puerto que no vale, opciones repetidas (se queda la primera) o comillas sin
  cerrar.
- El **salto** de `-J` no se inventa: se busca el equipo SSH del árbol con ese
  host, ese puerto y ese usuario; si no hay ninguno, se conecta **sin salto** y
  se dice.
- Como el equipo no está en el árbol, al pedir la contraseña no se ofrece
  guardarla en el baúl.

**⌛ Conexión temporal (no se guarda)…** abre una ficha con todo lo que tiene
un equipo (protocolo, usuario, autenticación —también una clave pegada—,
puerto, saltos, túneles, proxy, tmux, navegador…) que **conecta sin añadir
nada al árbol**. Está en la pantalla de inicio (y aprovecha lo escrito en la
conexión rápida), en el menú de la barra y en la paleta de órdenes. Y en la
ficha de **Nueva sesión**, junto a **Guardar** y **Guardar y conectar**, el
botón **⌛ Conexión temporal** conecta con lo que haya escrito, sin guardar el
equipo.

- Se nota que es temporal: la ventana avisa con **⏳ No se guarda (ni en el
  árbol, ni en los recientes)** y su pestaña lleva un **⌛** delante del
  nombre, con la explicación al pasar el ratón.
- Desde **Nueva sesión**, la conexión sale como si el equipo se hubiera
  guardado en la carpeta elegida: toma de ella el usuario, la autenticación,
  los saltos, el keepalive, el color, tmux… y le valen sus disparadores. El
  botón está al crear un equipo, no al editar uno que ya existe.
- No entra en el árbol, ni en los recientes, ni en los espacios de trabajo, ni
  en «reabrir las pestañas al arrancar». La contraseña, la passphrase, la
  clave pegada y el segundo factor que se escriban **valen solo para esa
  conexión y se olvidan al cerrar la pestaña**, con cualquier protocolo: nunca
  se ofrece guardarlos en el baúl. Con ella se borra también el perfil de su
  navegador tunelizado. Si la contraseña de la ficha estaba mal y la corriges
  cuando se pregunta, desde entonces se usa la corregida: al reconectar o
  duplicar la pestaña no se vuelve a enviar la mala.
- Sí queda lo que aceptas o pides aparte: la clave (o el certificado) del
  servidor que diste por buena y, si los tienes activados, el registro y la
  grabación automáticos de la sesión.
- El botón **Guardar en el árbol…** pide nombre y carpeta y la convierte en un
  equipo normal; desde ese momento sus secretos sí pasan al baúl.
- Mientras está abierta se usa como cualquier otra pestaña: SFTP, túneles,
  navegador tunelizado, grabación, difusión, saltos a través de equipos
  guardados…

### Ajustes

**⚙ Ajustes** abre una ventana con las categorías a la izquierda (con su
icono; al pasar el ratón se ve qué contiene cada una) y el contenido de la
elegida a la derecha, con su propio desplazamiento:

| Categoría | Qué contiene |
|-----------|--------------|
| General | Idioma, reabrir las pestañas al arrancar, Protecciones (las preguntas antes de pegar y de cerrar), modo presentación, avisos del sistema operativo, informes de fallo, Actualizaciones (aviso de versión nueva, **Descargarla e instalarla sola** y **Comprobar ahora**) y los enlaces `ssh://`, `sftp://`… |
| Apariencia | Temas y letra (**🎨 Temas…**), barra de título integrada (no en macOS), pestañas con salida nueva y marcas del árbol |
| Terminal | Terminal local, portapapeles del servidor (OSC 52), marcas de las órdenes e imágenes |
| Resaltado y enlaces | Direcciones web, si se abren con un clic o con `Ctrl+clic`, y reglas de resaltado: palabras, direcciones IP y MAC y expresiones regulares, cada una con su color |
| Teclado y ratón | Atajos, el botón derecho que pega, copiar al seleccionar, caracteres de palabra y, en macOS, la tecla Opción |
| Conexiones | Reconexión, keepalive, agente SSH, proxy de salida, perfiles de red y navegador tunelizado |
| Escritorio remoto y X11 | Cliente RDP, librería SSH, distribución de teclado del RDP y aplicaciones gráficas (X11) |
| Ficheros y registros | Editor de los ficheros remotos, ficheros seguidos, copias programadas y registro de sesiones |
| Baúl y seguridad | Bloqueo del baúl, desbloqueo con el sistema y Bitwarden |
| Barra del servidor | Mostrarla bajo los terminales SSH y **Elegir qué muestra…** (la configuración general) |
| Menú | Organizar la barra de arriba |
| Sincronización y copias | Importar y copias de seguridad, sincronización entre tus equipos y carpetas compartidas |
| Acerca de | Versión, edición, autor, licencia, enlaces, **✨ Novedades de esta versión** y **Buscar actualizaciones** |

- **Buscador**: arriba del todo, o con `Ctrl+F` (`⌘F` en macOS) con el foco
  en la ventana de ajustes. Al escribir se ven todos los apartados que
  coinciden, agrupados por categoría; la columna de la izquierda cuenta
  cuántos hay en cada una. Pulsar el título de una categoría lleva a ella.
  Escape o la **✕** borran lo escrito y vuelven a la categoría de antes.
- Busca por el principio de las palabras, sin distinguir mayúsculas ni
  tildes, en el idioma en uso, en el original en español y por sinónimos
  («contraseña» lleva al baúl, «fuente» a los temas). Si no hay nada, dice
  «Nada coincide».
- **Los números** (aquí y en toda la aplicación) llevan **⬆/⬇** a su
  derecha: se pueden mantener pulsadas para repetir, se apagan en el mínimo
  y el máximo, y el valor se puede escribir a mano o arrastrar de lado. La
  rueda del ratón encima **no** los cambia, para no moverlos sin querer al
  desplazar una ventana.
- La ventana es redimensionable (880×620 la primera vez) y recuerda la
  categoría elegida también entre arranques (ajuste `categoria_ajustes`, de
  cada equipo, que no se sincroniza).

### Muchas pestañas y barra de título integrada

**Cuando las pestañas no caben** en la fila, se desplazan sin que aparezca
ninguna barra de desplazamiento:

- con la **rueda del ratón** sobre la fila;
- con las flechas **‹** y **›**, que solo salen cuando hace falta: cada
  pulsación deja entera a la vista la siguiente pestaña y, mantenidas
  pulsadas, siguen desplazando;
- arrastrando una pestaña junto a un borde, mientras se cambia de sitio.

La pestaña activa queda siempre a la vista: al cambiar de pestaña, al abrir
o cerrar una y al cambiar el ancho de la ventana. El botón de la derecha
(tres renglones, **Todas las pestañas**) abre la lista de todas, con su
estado y su icono; un clic salta a la elegida. La cruz de cerrar de cada
pestaña sale apagada hasta pasar el ratón.

**Barra de título integrada**: es el ajuste del mismo nombre de
**⚙ Ajustes → Apariencia → Ventana**. Viene activado de fábrica en Windows;
en Linux está disponible pero apagado, y en macOS no se ofrece. Se cambia en
caliente, sin reiniciar. Con él activado:

- La ventana va sin la barra del sistema, y la barra de arriba de GodRemote
  lleva **minimizar**, **maximizar/restaurar** y **cerrar** (el de cerrar se
  pone rojo al pasar el ratón).
- Arrastrando el hueco libre de la barra se mueve la ventana; con doble clic
  se maximiza o se restaura.
- Los bordes y las esquinas redimensionan la ventana.
- Cerrar pregunta lo mismo que el cierre del sistema: sesiones conectadas,
  ficheros sin guardar, etc.
- Los botones y el arrastre funcionan también con un diálogo abierto.
- Es un ajuste de cada máquina: no se sincroniza.

**Con poco ancho** (con barra integrada o sin ella), la barra de arriba
primero se compacta, luego deja de mostrar el nombre «GodRemote» y, si aun
así no cabe, pasa a dos filas: no queda ningún botón oculto. En la cabecera de
un terminal y en las barras del explorador, lo de la derecha baja a otra fila
si no cabe, y la ruta del explorador también. La barra de arriba deja el mismo
espacio encima que debajo, así que el texto queda centrado y no pegado al
borde de la pantalla o de la ventana (también en las ventanas desacopladas).

### La ventana se abre como la dejaste

GodRemote recuerda cómo estaba la ventana al cerrarlo y se abre igual:

- el **tamaño** y el **sitio**, y **maximizada** si lo estaba. En ese caso
  recuerda también el tamaño que tenía antes, y a él vuelve al restaurarla;
- el **ancho del árbol**;
- las **carpetas plegadas** del árbol, también las de inventario y las
  compartidas. Buscar un equipo no las cambia.

Se guarda medio segundo después de que la ventana deje de cambiar, y al
cerrar: vale también si se apaga el equipo sin cerrar GodRemote. La primera
vez se abre a 1280×800 y con todo desplegado.

- **Si el monitor de ayer ya no está**, o la ventana quedaría fuera o casi
  fuera de la pantalla, se abre entera en uno de los que hay. Cuando vuelva
  ese monitor, vuelve a él, salvo que mientras tanto la hayas movido. Si la
  dejaste asomando a propósito por un borde, así se queda.
- Entre monitores de distinta escala se ve igual de grande, y no crece ni
  encoge de un arranque a otro.
- Un segundo GodRemote abierto a la vez sale un poco apartado del primero,
  para no taparlo, y avisa: cada uno guarda sus datos enteros, así que lo que
  cambies en los dos a la vez se puede perder (queda lo que guarde el último).
  Mientras no lo muevas, no cambia el sitio que se recuerda.
- En Linux con **Wayland**, que no dice a las aplicaciones dónde están, se
  recuerdan el tamaño y si estaba maximizada, pero no el sitio.
- Es de cada equipo (`ventana-principal.json`): no se sincroniza ni entra en
  la copia de seguridad. Para volver a la primera vez, borra ese fichero con
  GodRemote cerrado.

### Pestañas en ventanas propias

Cualquier pestaña (terminal SSH, Telnet, serie o local, explorador SFTP/FTP,
escritorio remoto integrado, editor de ficheros remotos, fichero que se sigue,
comparación de ficheros, novedades) se puede llevar a una ventana propia del
sistema, con la misma conexión y sin reconectar:

- **Desacoplar**: clic derecho en la pestaña → **Desacoplar en una
  ventana**, la orden **Desacoplar la pestaña en una ventana** de la paleta,
  o arrastrando la pestaña fuera de la barra (sale «Suéltala para abrirla en
  su propia ventana» y la ventana se abre donde se suelta).
- Dentro funciona todo lo de la pestaña: teclado, portapapeles, atajos y
  snippets, menú del botón derecho, búsqueda, barra del servidor, difusión,
  grabar y registrar. Al cambiar el tamaño de la ventana, el terminal y el
  escritorio remoto se adaptan. Al desacoplar un terminal se conservan sus
  columnas, para no cortar lo ya escrito.
- El título es el de la pestaña, con 🔔 o ❗ si hay un aviso, y debajo de su
  barra va el color de la carpeta o del equipo. Si la barra de título
  integrada está activada, también la usan.
- **⬅ Volver a la ventana principal** (en su barra o en la paleta) la
  devuelve al final de la barra de pestañas. **Cerrar la ventana cierra la
  pestaña**, con la misma pregunta de siempre si hay sesión conectada.
- En la principal, las sueltas no salen en la fila ni en la vista dividida;
  en **Todas las pestañas** salen como «(en otra ventana)» y al pulsarlas se
  trae su ventana al frente.
- «Reabrir las pestañas al arrancar» y los espacios de trabajo recuerdan qué
  pestañas iban sueltas, y se recuerda dónde quedó la ventana de cada equipo
  (`ventanas.json`).
- La pestaña «Servidor X» no se desacopla: para tener cada aplicación en su
  ventana está «cada una en su ventana» en los ajustes del servidor X.

### Paleta de órdenes y atajos

**Ctrl+Mayús+P** abre una caja de búsqueda sobre todo lo que se puede abrir:
pestañas abiertas, equipos del árbol (por nombre, carpeta, usuario,
dirección o `#etiqueta`), snippets, túneles, espacios de trabajo, las
últimas órdenes del historial del equipo de la pestaña activa y acciones
(terminal local, vista dividida, difusión, ajustes…). Se escribe parte del
nombre —varias palabras, sin acentos, o algunas de sus letras, salteadas:
«prd» encuentra «producción»—, se elige con las flechas e Intro lo abre. Las
pestañas abiertas y los túneles se encuentran también por la `#etiqueta` de su
equipo, y «Nuevo equipo…», como «nueva sesión». Si lo elegido abre una ventana
o un panel donde escribir, el teclado va ahí; si no, vuelve al terminal.

| Atajo de fábrica | Hace |
|------------------|------|
| `Ctrl+Mayús+P` | Paleta de órdenes |
| `Ctrl+Tab` · `Ctrl+AvPág` | Pestaña siguiente |
| `Ctrl+Mayús+Tab` · `Ctrl+RePág` | Pestaña anterior |
| `Ctrl+Mayús+T` | Terminal local nuevo |
| `Ctrl+Mayús+W` | Cerrar la pestaña |
| `Ctrl+Mayús+Z` | Reabrir la última pestaña cerrada |
| `Ctrl+Mayús+N` | Otra consola en el mismo equipo (con el foco en un terminal SSH) |
| `Ctrl+Mayús+F` | Buscar en el terminal |
| `Ctrl+Mayús+A` | Panel de actividad |
| `Ctrl+Mayús+M` | Modo presentación (tapar nombres, usuarios y direcciones) |
| `Ctrl+Mayús+⬆` / `Ctrl+Mayús+⬇` | Ir al indicador anterior / siguiente del terminal (véase «Navegar por las órdenes») |
| `Ctrl+C` · `Ctrl+Mayús+C` · `Ctrl+Insert` | Copiar lo seleccionado en el terminal (macOS: `Cmd+C`) |
| `Ctrl+V` · `Ctrl+Mayús+V` · `Mayús+Insert` | Pegar en el terminal (macOS: `Cmd+V`) |

Los de fábrica llevan Mayús o una tecla que la shell no usa con Ctrl:
`Ctrl+W`, `Ctrl+T` y las demás combinaciones de la shell siguen llegando al
terminal.

**Reabrir la última pestaña cerrada.** `Ctrl+Mayús+Z` vuelve a abrir la
última pestaña que se cerró, **en su sitio y con su nombre y su color**. Se
recuerdan las **cinco** últimas, de la más reciente a la más vieja; la acción
está también en la paleta y entre las órdenes que se pueden poner en la barra
de menús, y su atajo se cambia en **⚙ Ajustes → Teclado y ratón → Atajos de
teclado** («Reabrir la pestaña cerrada»). Vale para terminales, exploradores
(SFTP y FTP, que vuelven a sus carpetas), escritorios remotos y ficheros que
se seguían (desde su final). **No** se reabren las conexiones temporales ni
las rápidas (no están en el árbol), el editor de un fichero remoto, una
comparación de ficheros, las novedades ni la shell de un contenedor. Nada de
esto se escribe en disco: al cerrar GodRemote no queda ninguna.

**⚙ Ajustes → Teclado y ratón → Atajos de teclado** enseña cada acción con sus
combinaciones:

- **Cambiar…** espera la combinación siguiente y sustituye las que tenga la
  acción; Esc cancela.
- **➕** añade otra combinación y **×** quita una.
- **Restablecer** vuelve a las de fábrica de esa acción; **Restablecer
  todos**, a las de todas.

Las acciones de **En toda la aplicación** funcionan con el foco en
cualquier parte, también en un escritorio remoto (que entonces no las
recibe). El interruptor **Atajos de la aplicación (paleta de órdenes y
pestañas)** las desactiva todas. Las de **En el terminal (con el foco en
él)** solo actúan con el foco en un terminal y no dependen de ese
interruptor; las de los indicadores solo actúan en su pantalla normal (en
vim o less la tecla sigue siendo del programa).

Combinaciones que no se aceptan:

- una que ya tenga otra acción o un snippet;
- `Ctrl+C`, `Ctrl+V`, `Ctrl+X`, `Ctrl+Insert`, `Mayús+Insert` o
  `Mayús+Supr`, salvo para copiar o pegar, porque el sistema las convierte
  en copiar y pegar.

Si se asigna una combinación que usa el terminal (`Ctrl+W` borra la palabra
en bash, `Ctrl+D`, `Alt+letra`, `F1–F12`…), se avisa y queda marcada con ⚠:
desde entonces no llega al programa del servidor.

Para cerrar pestañas con `Ctrl+W`, como en los navegadores, sin perder
`Ctrl+W` en bash: al asignarla, pulsa la combinación con el **Ctrl de la
derecha**. «Ctrl derecho+W» solo actúa con ese Ctrl, y `Ctrl+W` con el
izquierdo sigue llegando al terminal. Los snippets también admiten el Ctrl
derecho.

La paleta, los menús y las ayudas enseñan los atajos asignados. Se guardan en
`settings.json` (clave `teclado`) y viajan con la sincronización.

En la misma categoría, **⚙ Ajustes → Teclado y ratón**, hay tres opciones más:

- **El botón derecho pega en el terminal** (apagado de fábrica): pega como en
  PuTTY, con el aviso de varias líneas, y el menú del terminal pasa a
  **Ctrl+clic derecho**. Si el programa del servidor usa el ratón (htop,
  mc…), el botón derecho sigue siendo suyo; con Mayús, vuelve a ser del
  terminal.
- **Copiar al seleccionar en el terminal** (apagado de fábrica): al soltar el
  ratón, o tras un doble o triple clic, lo seleccionado se copia al
  portapapeles.
- **Caracteres de palabra (doble clic)**: los que cuentan como parte de una
  palabra además de letras y números. De fábrica son `-#%&+,./:=?@\_~`, los
  del terminal de GNOME más los dos puntos (Windows Terminal hace lo
  contrario y corta en `/ . :`). El `.`, `,`, `:` y `?` del final de una
  palabra no entran salvo que se pulse sobre ellos: `fichero.rs:42:` da
  `fichero.rs:42`.

**La tecla Opción en macOS.** De fábrica escribe los caracteres de la
distribución, como Terminal.app e iTerm2. En un Mac español: Opción+2 = @,
Opción+3 = #, Opción+1 = |, Opción+º = \, Opción+ç = }…

- Funciona en el terminal, en los campos de texto y en los escritorios
  remotos RDP y VNC. En estos, el carácter llega como texto y el equipo
  remoto lo teclea con su distribución.
- Mientras tanto, ningún atajo con Alt (de la aplicación, del terminal o de
  los snippets) actúa con Opción+letra, número, signo o espacio. Si se
  asigna uno así en **⚙ Ajustes → Teclado y ratón**, sale un aviso ⚠.
- El ajuste **Tecla Opción (macOS)**, que solo sale en macOS, ofrece
  **Escribe caracteres (@, #, €…)** (de fábrica) o **Funciona como Meta
  (Esc+tecla)**, para los atajos de Emacs y de bash: Opción+b envía `Esc b`
  y Opción+. envía `Esc .`. Es de cada equipo y no se sincroniza (clave
  `tecla_opcion`).

En Windows y Linux, **AltGr** escribe sus caracteres (`@ # € [ ] { } \ |`)
en el terminal sin que lo intercepte ningún atajo de fábrica, y **Alt** es
Meta: Alt+letra, Alt+. y Alt+número envían Esc y la tecla.

### Menú de la barra superior

En **⚙ Ajustes → Menú**, **Organizar la barra de arriba** enseña la barra de
arriba como un árbol que se puede cambiar; la barra se actualiza al momento.

- **Arrastrar** un elemento lo cambia de sitio (una línea marca dónde cae);
  soltarlo sobre un grupo lo mete dentro y sacarlo lo saca.
- La casilla de cada fila lo muestra u oculta. Lo oculto sigue en la paleta
  de órdenes (Ctrl+Mayús+P).
- **➕ Nuevo grupo…** crea un menú con nombre y, si se quiere, un icono. Un
  grupo dentro de otro es un submenú (hasta 4 niveles). Por ejemplo, un
  grupo «Configuraciones» con Temas, Ajustes y Herramientas dentro.
- **➕ Acción…** añade cualquier acción de la paleta (vista dividida,
  bloquear el baúl, **ℹ Acerca de**, nuevo snippet…), con buscador; **➕
  Separador** pone una raya. «ℹ Acerca de» ya no está de fábrica en
  **🛠 Herramientas**: vive en **⚙ Ajustes → Acerca de**, y una barra
  guardada que lo tenga sigue funcionando.
- Con el botón derecho sobre una fila: mover arriba o abajo, sacar del
  grupo, meter en otro, ocultar, cambiar el nombre o el icono y borrar. Los
  botones de fábrica no se borran, solo se ocultan.
- **Restablecer** vuelve a la barra de fábrica.
- **⚙ Ajustes** no se puede ocultar: si queda dentro de un grupo oculto, sale
  al final de la barra.
- Dentro de un grupo, los botones con desplegable (Carpeta, Terminal local,
  Snippets, Herramientas, Espacios, Baúl) se abren como submenús, y las
  acciones enseñan su atajo.
- Los nombres de los grupos son tuyos y no se traducen. Se guarda en los
  ajustes y viaja con la sincronización; mientras no se toque, se usa la
  barra de fábrica de cada versión.

### Abrir desde fuera: enlaces ssh:// y línea de órdenes

GodRemote se puede abrir desde la línea de órdenes o desde un enlace (de una
página web, un documento u otra aplicación). Cada destino abre una pestaña:

```bash
godremote ssh://ana@servidor:2222        # también sftp://, rdp://, vnc:// y telnet://
godremote sftp://ana@servidor/srv/www    # SFTP en esa carpeta (/~/… es relativa a la personal)
godremote ssh ana@servidor[:puerto]      # lo mismo, tecleado; también sftp, rdp, vnc y telnet
godremote --abrir "Producción/web-01"    # un equipo guardado: por su nombre, su ruta o su identificador (también --open)
godremote --espacio "Guardia"            # un espacio de trabajo guardado (también --workspace)
godremote --help                         # (o --ayuda) la ayuda; --version, la versión
```

- **Enlaces**: antes de conectar se pregunta «Se ha pedido abrir un enlace:
  ¿conectar?». La dirección se enseña rehecha a partir de lo comprobado,
  entera, con el protocolo, el equipo, el puerto, el usuario y la carpeta
  cada uno en su línea. El foco va a «Cancelar» y Escape cancela.
  - Si el equipo coincide con uno guardado (mismo equipo y, si el enlace los
    dice, mismo puerto y usuario), se dice cuál y se usa su ficha: usuario,
    autenticación y saltos. Si no, es una conexión rápida sin nada guardado.
  - La contraseña que traiga el enlace se ignora, y se avisa; también sus
    parámetros.
- **Lo tecleado** (`godremote ssh …`, `--abrir`) se abre sin preguntar. Si a
  un destino SSH o SFTP le falta el usuario y no hay equipo guardado, se
  pregunta «¿Con qué usuario?». Todo entra por el mismo camino que la
  conexión rápida y el doble clic, así que cuenta en «🕘 Recientes».
- **Una sola ventana**: si GodRemote ya está abierto con la misma carpeta de
  datos, la nueva invocación le pasa los destinos y termina; la ventana
  abierta abre las pestañas y pide atención al sistema. Se desactiva en
  **⚙ Ajustes → General → Enlaces ssh://, sftp://… y línea de órdenes → Abrir los
  enlaces en la ventana que ya esté abierta** (activado de fábrica).
  `godremote` sin destinos abre otra ventana, como siempre.
- **Registrar los enlaces en el sistema** (en esa misma sección): **Usar
  GodRemote para los enlaces ssh://, sftp://…** hace que el sistema abra con
  GodRemote los cinco esquemas, solo para tu usuario y sin permisos de
  administrador. **Dejar de usarlo** deshace solo lo que registró GodRemote.
  Debajo se ve quién los abre ahora.
  - En Linux usa `xdg-mime` (paquete `xdg-utils`). Con el `.deb` usa su
    propio `.desktop`, que ya declara los esquemas; desde el `.tar.gz` o una
    compilación propia escribe antes
    `~/.local/share/applications/<programa>-enlaces.desktop`.
  - En Windows escribe en `HKEY_CURRENT_USER\Software\Classes\<esquema>`.
- **Argumentos que no se entienden**: mensaje y código de salida 2, sin abrir
  nada. Si no hay consola para leerlo, sale también en un cuadro de diálogo.

### Protecciones

- **Pegar varias líneas**: antes de enviarlas, el terminal enseña lo que hay
  en el portapapeles y pregunta (Intro pega, Esc cancela). En una shell cada
  línea se ejecuta según llega, así que un pegado equivocado puede ser caro.
- **Cerrar con sesiones vivas**: al cerrar una pestaña conectada —o varias
  de golpe, o la propia aplicación con sesiones o túneles en marcha— se
  pregunta antes. El foco va a «Cancelar»: una tecla de más no cierra nada.
  Una pestaña que aún está conectando se cierra sin preguntar y corta el
  intento.
- **Cerrar con ficheros sin subir**: si has guardado en tu editor algo que no
  ha llegado al servidor, al cerrar la pestaña o la aplicación se pregunta y
  se dice en qué carpeta queda la copia.
- **Una pregunta cada vez**: las que salen solas (la contraseña de una
  conexión, la huella de un servidor nuevo, una clave que ha cambiado…) salen
  de una en una. La que está en pantalla se queda y la nueva espera. Intro y
  Escape son solo de la de encima. Y no cortan lo que estés escribiendo en
  otro sitio (la ficha de un equipo, un `sudo` en el terminal): esperan a que
  pares un segundo, o a que pulses Intro, Escape, Tab o el ratón.
- **Color por carpeta**: en la ficha de una carpeta (o de un equipo), o con
  clic derecho → **Color** en el árbol, se elige un color; sus pestañas lo
  llevan debajo del título y en una franja sobre el terminal, y el árbol lo
  marca junto al nombre (véase «Árbol: arrastrar, colores y marcas»). Rojo
  para producción, por ejemplo. Bajo la pestaña y sobre el terminal se
  oscurece o se aclara lo justo para que se distinga del fondo (un
  contraste de 3:1).

Las dos primeras preguntas se pueden quitar en **⚙ Ajustes → General →
Protecciones**; la de los ficheros sin subir, no.

### Modo presentación

Un interruptor que **tapa en toda la interfaz los nombres de los equipos, los
usuarios, las carpetas y las direcciones IP**, dejándolos como `equipo-1`,
`usuario-1`, `carpeta-1` y `10.0.0.1`. Para compartir la pantalla en una
reunión, grabar un vídeo o mandar una captura pidiendo ayuda.

La correspondencia **es estable** mientras GodRemote esté abierto: el mismo
equipo sale siempre como el mismo `equipo-3`, aunque se quite y se vuelva a
poner el modo, así que se puede seguir hablando de «el equipo-3» toda la
reunión. Un equipo y su dirección llevan **el mismo número**: `equipo-3`
conecta a `10.0.0.3`. Una dirección tapada sigue pareciendo una dirección
(`10.0.0.3`, `fd00::3`) para que no se descuadre nada, y `localhost`,
`127.0.0.1` y `::1` se dejan como están, que no dicen quién es nadie.

**Se pone y se quita de cuatro maneras**, porque casi siempre hay que
hacerlo con la pantalla ya compartida:

- **Ctrl+Mayús+M** (cambiable en ⚙ Ajustes → Teclado y ratón).
- Un botón en la barra de arriba, si lo pones en **⚙ Ajustes → Menú**.
- **⚙ Ajustes → General → Modo presentación**.
- Pulsando el aviso **🕶 Modo presentación** que, mientras está puesto, sale
  en amarillo en el extremo derecho de la barra de estado. Ese aviso está
  siempre a la vista a propósito: nadie debería trabajar una hora creyendo
  que los nombres que ve son los de verdad.

**Qué se tapa**: todo lo que pinta GodRemote. El árbol (con recientes,
favoritos y vistas), las pestañas —su título, el que les hayas puesto, su menú
y su texto flotante— en la ventana principal, en mosaico o sueltas, la barra
de estado, los avisos, también los del escritorio, las preguntas al conectar
(la contraseña, un servidor desconocido o uno que ha cambiado de clave; las
huellas no se tapan), las líneas que GodRemote escribe en el terminal
(«Conectando a…», un error), la barra de información del servidor con sus
paneles, el explorador, los ficheros seguidos, comparados y vigilados, las
copias programadas, los túneles, el navegador tunelizado, Wake-on-LAN, los
contenedores, los paneles de actividad y de estado, la orden en varios
equipos, la lista de «Conectar con todos», la vista previa de «Crear varios de
una lista…», los desplegables para elegir un equipo, el historial de órdenes,
los snippets, los disparadores, los espacios de trabajo, las carpetas
compartidas, los inventarios, la sincronización, las credenciales del baúl,
las entradas de KeePass y de Bitwarden, los ajustes y la ventana del
diagnóstico.

Lo que no es un equipo lleva su propia palabra: `credencial-1`, `vista-1`,
`espacio-1`, `pestaña-1`. Las etiquetas no se enseñan, porque pueden decir
cualquier cosa. La paleta de órdenes y los desplegables de equipos salen
tapados pero **siguen buscando por los nombres de verdad**: se teclea el
nombre real y sale la fila tapada.

**Las notas de los equipos no se enseñan**, porque hay quien apunta
contraseñas en ellas: al pasar el ratón sale «Tiene notas», la pestaña y «Ver
notas» dicen «Con el modo presentación no se enseñan.», y en la ficha hay que
pulsar **Mostrar**. Buscar en ellas sigue funcionando.

**Qué no se tapa, y conviene saberlo:**

- **Lo que escribe el servidor en el terminal.** Si pone su nombre en el
  `prompt`, eso lo escribe él; taparlo sería reescribir la pantalla del
  terminal. Lo mismo vale para la salida de una orden en varios equipos y para
  el contenido de un fichero abierto o seguido. Las líneas de GodRemote sí
  salen tapadas si el modo estaba puesto al escribirlas; al registro de la
  sesión y a la grabación `.cast` van con los nombres de verdad. Mientras
  dura, las reglas que resaltan direcciones IP y MAC dejan de pintarlas, para
  no señalarlas (una expresión regular tuya que las busque sí sigue pintando).
- **Los nombres de los ficheros, los contenedores y las imágenes**: son
  contenido. Si llevan dentro un nombre conocido (`web-01.conf`, `/home/ana`),
  esa parte sí se tapa.
- **Lo que se copia al portapapeles**: «Copiar como orden ssh», las notas de
  un equipo, copiar un panel de la barra del servidor, «Copiar lo que se sabe
  de él» del panel de estado o el informe de diagnóstico. Ahí se piden los
  datos de verdad.
- **Lo que se escribe en un fichero**: el registro de las sesiones, las
  grabaciones `.cast`, el historial de órdenes, el informe de diagnóstico
  exportado y los ajustes. El informe tiene su propia casilla «Ocultar
  nombres y direcciones» para cuando se manda a un tercero.
- **El campo en el que se escribe.** Los campos con un nombre, una dirección o
  una ruta (la ficha de un equipo, los túneles, los ajustes…) salen tapados
  hasta que se pulsan; entonces sale el dato de verdad, que es el que se
  edita, y al salir se vuelve a tapar. Renombrar una pestaña empieza con el
  campo vacío: dejarlo así no la cambia. Lo que tecleas en la conexión rápida,
  en el buscador del árbol, en la paleta o en «Crear varios de una lista…» se
  ve.
- **El nombre del perfil de red** del trocito 🌐 de la barra de estado: es
  el sitio desde el que te conectas (oficina, casa), no un servidor, y
  durante una demostración interesa saber por dónde sales. Si lleva dentro el
  nombre de un equipo o de una carpeta del árbol, esa parte sí se tapa.

**Conectar usa siempre los datos de verdad**: el modo presentación es de la
pantalla, no de los datos. Ni el árbol, ni los ajustes, ni el baúl cambian,
y hay una prueba automática que lo fija.

El ajuste **se guarda** al salir, para que una grabación no se quede al
descubierto si hay que reiniciar a media reunión (dejarlo puesto sin querer
se nota, porque el aviso de la barra no se va). **No se sincroniza** entre
equipos: depende de qué pantalla se esté compartiendo.

### Diagnóstico de conexión

Cuando un equipo no conecta, **🩺 Probar conexión…** recorre la conexión
paso a paso, como un `ssh -vvv` pero legible: dice dónde falla, qué suele
significar y qué probar. No abre ninguna pestaña. Está en tres sitios:

- el menú contextual del equipo en el árbol (también en las carpetas de
  inventario);
- su ficha, que prueba lo que haya escrito, contraseña o clave incluidas, sin
  guardarlo;
- **🩺 Diagnosticar**, junto al mensaje de error de una pestaña (terminal,
  explorador SFTP o FTP, o escritorio remoto) que no pudo conectar.

**▶ Empezar** lo lanza, **⟳ Repetir** lo vuelve a lanzar y **⏹ Detener** lo
para. Cada paso lleva su resultado (✔, ⚠ o ✖), lo que ha tardado y lo que se
ha visto:

- **Configuración resuelta**: dirección, puerto, usuario, autenticación (si la
  contraseña o la passphrase están en el baúl o salen de KeePass o de
  Bitwarden), saltos, proxy de salida y si tiene permitidos los algoritmos SSH
  antiguos. Lo heredado dice de qué carpeta sale.
- **DNS**: todas las direcciones del nombre.
- **TCP**: cada dirección por orden hasta que una conteste. Distingue
  *rechazada* (nadie escucha en ese puerto), *sin respuesta* (no hay camino)
  y *tiempo agotado*.
- **Proxy de salida**, si lo hay: DNS y TCP hasta el proxy, y si abre el
  camino.
- **Saltos**: cada uno con sus mismos pasos, a través del anterior.
- **SSH y SFTP**:
  - la versión que anuncia el servidor;
  - los algoritmos acordados (intercambio de claves, clave de host, cifrado,
    MAC, compresión), señalando los antiguos; si no hay ninguno en común, qué
    ofrece el servidor y si se arregla permitiéndolos;
  - la clave del servidor y su huella frente a `known_hosts`: coincide, nueva,
    cambiada (con la que había guardada y qué hacer) o revocada (`@revoked`);
  - los métodos de autenticación que admite y, si se pide, la autenticación;
  - por último, abre un canal y ejecuta `true` (en SFTP, pide el subsistema
    `sftp`).
- **Telnet**: lo primero que envía el servidor.
- **VNC**: versión RFB, tipos de seguridad y cuál usaría GodRemote.
- **RDP**: la negociación X.224 (qué protocolo elige el servidor, si exige
  NLA, si aún admite la seguridad estándar sin TLS) y, con el cliente
  integrado, el certificado TLS y su huella frente a lo guardado.
- **Serie**: que el puerto exista y se pueda abrir.
- **FTP y FTPS** (solo en la edición completa; en la reforzada, un paso dice
  que no tiene FTP):
  - el saludo del servidor;
  - el cifrado: **Cifrado (AUTH TLS)** en FTPS explícito (si el servidor no
    lo admite, falla con el consejo de no pasar a «Sin cifrar») o **TLS
    (FTPS implícito)**; sin cifrar, un aviso;
  - el **Certificado TLS**: si lo firma una autoridad conocida para ese
    nombre, vale; si no, su huella frente a la guardada (nueva, coincide o
    cambiada, con las dos huellas);
  - el cifrado de los canales de datos y las **Funciones del servidor
    (FEAT)**, con lo que supone lo que falte;
  - con la autenticación: la entrada (o la anónima), la **Carpeta inicial**
    y un listado en modo pasivo, también a través de saltos.

**Probar también la autenticación** (en SSH, SFTP, FTP y los equipos con saltos)
viene desmarcada, porque puede pedir un segundo factor o contar como un
intento fallido en el servidor.

- **Marcada**: usa las credenciales como una conexión normal (baúl, agente,
  KeePass, Bitwarden, TOTP) y hace un solo intento. Si la clave del servidor
  (o el certificado FTPS) es nuevo, se pregunta y se guarda, como al
  conectar. En FTP sin cifrar, la contraseña solo se envía si al conectar se
  eligió **No volver a avisar para este equipo**.
- **Sin marcar**: una clave nueva se acepta solo para la prueba, sin
  guardarla, y no se envía más que el usuario. Para pasar por un salto hay
  que autenticarse en él: sin la casilla solo se llega al primero.

**📋 Copiar** y **💾 Exportar informe…** dan el informe en texto, con la
versión de GodRemote, la edición, el sistema operativo y todos los pasos.

- Nunca lleva contraseñas, claves, passphrases ni códigos, ni nada del baúl.
  De una entrada de Bitwarden, solo su nombre (y al ocultar, ni eso).
- **Ocultar nombres y direcciones** (marcada de inicio) cambia los nombres de
  equipos, las direcciones IP, los usuarios, las carpetas y las rutas
  personales por marcadores (`equipo-1`, `ip-1`, `usuario-1`, `carpeta-1`,
  `ruta-1`), siempre el mismo para el mismo valor, y omite lo que escribe el
  propio servidor.

Solo se prueban la dirección y el puerto configurados del equipo y los de sus
saltos: no recorre puertos ni redes.

### Encender un equipo apagado (Wake-on-LAN)

En la ficha del equipo, el apartado **Encendido (Wake-on-LAN)** tiene un campo
**Dirección MAC** (opcional) y, si hace falta, la **Dirección de destino** y el
**Puerto** (de fábrica, la difusión general de la red local y el 9).

- En el clic derecho del equipo aparece **💡 Encender (Wake-on-LAN)**, que
  manda el paquete mágico y dice a dónde lo ha mandado. Sin dirección MAC, la
  entrada sale desactivada y explica por qué.
- **No hay respuesta**: que el paquete salga no quiere decir que el equipo
  arranque, así que GodRemote solo dice «paquete enviado». A continuación
  prueba cada 5 segundos, hasta tres minutos, el puerto del protocolo del
  equipo y avisa cuando contesta o cuando se rinde.
- La MAC se admite con «:», con «-» o sin separadores. El paquete solo se
  manda a **direcciones de difusión o de la red local**: a una dirección de
  Internet no se manda nada y se dice por qué.
- La dirección MAC sí viaja en las carpetas compartidas (es un dato del equipo
  y el paquete solo sale cuando lo pides tú); la dirección de destino y el
  puerto, no: con ellos, quien publica elegiría a dónde mandas un paquete.

### Órdenes al conectar y ejecutar en varios equipos

- **Órdenes al conectar**: en la ficha de un equipo SSH (Avanzado) se
  escriben las órdenes que deben teclearse solas en cuanto la shell termina
  de saludar, también al reconectar (con tmux, solo cuando la sesión se
  acaba de crear; véase «tmux: volver a la misma sesión tras un corte»).
  Admiten las variables de los snippets (`{{host}}`, `{{usuario}}`,
  `{{nombre}}`, `{{fecha}}`…).
- **Ejecutar en varios equipos**: clic derecho sobre una carpeta (o sobre
  una vista guardada) → **▶ Ejecutar una orden en sus equipos…** (o desde la
  paleta). Se eligen los equipos SSH, se escribe la orden (o se parte de un
  snippet) y GodRemote la lanza en todos, unos pocos a la vez, mostrando de
  cada uno su salida, su código y lo que tardó. Se puede cancelar, copiar la
  salida de uno o de todos y guardarla en un fichero. Con más de un equipo
  se pide una confirmación más.
- **Agrupar las salidas iguales**, en la ventana de resultados, junta los
  equipos que han dado la misma salida con el mismo código (al comparar solo
  se ignoran los espacios al final de línea y las líneas vacías del final).
  Cada grupo sale una vez, del más numeroso al menos, con cuántos y cuáles
  equipos lo forman; el mayor va marcado «(mayoritario)». En los demás se
  ven las líneas añadidas (+, en verde) y quitadas (−, en rojo) respecto al
  mayoritario, o **Ver la salida entera**; si son demasiado grandes para
  compararlas, se dice y se enseñan enteras. Los que no conectaron o
  agotaron el tiempo forman grupos por motivo. Con la opción marcada,
  **Copiar todo** y **Guardar todo…** sacan el informe agrupado. De fábrica
  la vista sigue sin agrupar.

### Conectar con todos los equipos de una carpeta

Clic derecho sobre una carpeta → **🔌 Conectar con todos (8)…**: una lista con
casillas y todo abierto de una vez. Está también en el menú de una **vista
guardada** y en el de las carpetas de **inventario** y **compartidas**. El
número cuenta los equipos de las subcarpetas; si no hay ninguno, no sale.

- **La lista** dice de cada equipo el nombre, la subcarpeta y la dirección.
  En una vista, el que está solo por lo que dicen sus notas lleva «en las
  notas». Vienen marcados los que se abren en una pestaña (SSH, Telnet, serie,
  RDP, VNC, SFTP y FTP) y sin marcar los que abren un programa de fuera (el
  RDP con el cliente del sistema), que lo dicen. **Todos** y **Ninguno**
  marcan y desmarcan de golpe.
- Los que ponen **ya conectado** se aprovechan: no se abre otra pestaña.
- **Ponerlos en mosaico** los reparte en la vista dividida. Solo van los
  terminales y caben 16; el resto se queda en su pestaña. Si al final no
  quedan al menos dos, vuelve la vista que hubiera.
- **Escribir en todos a la vez** enciende la difusión **cuando han acabado de
  conectar** y solo en los que han entrado. Sale siempre sin marcar. Se apaga
  como cualquier difusión.
- El botón dice cuántos van: **Conectar con 8**. A partir de 20 lo vuelve a
  preguntar.

**Van de cuatro en cuatro**: hasta que uno no entra o falla, no empieza el
siguiente. Un servidor SSH que acepta la conexión y se queda callado falla a
los 30 segundos. A cualquier otro que no entre ni falle se le da un minuto,
sin contar lo que tardes en contestar a una pregunta; después cuenta con los
que no han entrado y se sigue con los demás (su pestaña lo sigue intentando).
El que arregles en su pestaña antes de que acabe la tanda cuenta como los
demás, también para escribir en todos a la vez.

Con el baúl bloqueado, se pide una vez antes de empezar. Lo que pregunta cada
equipo (contraseña, huella, código, y la contraseña del RDP que se abre en
otro programa) sale de uno en uno: la pregunta que está en pantalla se queda y
la siguiente espera. Si varios pasan por el mismo salto nuevo, su clave se
pregunta una vez y la respuesta vale para todos, también si es que no.

**Se puede parar** en cualquier momento: en **⏱ Actividad**, donde se ve
cuántos van, y en la propia pregunta mientras haya una en pantalla. Los que ya
han entrado se quedan abiertos, los que estaban a medias se cierran y no
empieza ninguno más.

Al acabar sale **un solo aviso** que dice cuáles no han entrado. En **⏱
Actividad**, **➡ Ir** lleva a la primera de esas pestañas. Una tanda no cambia
los «Recientes».

### Crear varios equipos de una lista

Clic derecho en el hueco libre del árbol (para la raíz) o en una carpeta →
**➕ Crear varios de una lista…**. Arriba se pega la lista, **un equipo por
línea**; cada línea puede ser:

- `usuario@host:puerto` (el puerto, opcional), o un host a secas;
- una **orden `ssh` entera**, tal cual se copia de otro sitio
  (`ssh -p 2222 -i ~/.ssh/clave ana@web-01`, con `-J` para el salto): la lee
  el mismo analizador que la conexión rápida, y **solo la lee, nunca la
  ejecuta**;
- una **fila de CSV**, separada por comas, puntos y comas o tabuladores. Si la
  primera línea es una cabecera se entienden los nombres `nombre, host,
  usuario, puerto, etiquetas, protocolo, clave, notas` (y sus equivalentes en
  inglés); sin cabecera se supone ese mismo orden.

Las líneas vacías y las que empiezan por `#` se saltan.

Debajo se elige **lo común a todos**: *Carpeta*, *Protocolo*, *Usuario* (para
las líneas que no lo traigan), *Autenticación*, *Etiquetas*, *Repetidos*
(saltarlos o crearlos igual) y *Color para sus pestañas*. **Lo que traiga la
línea manda sobre eso**: un `root@` en el host gana al usuario de la columna,
y se avisa.

La **vista previa** enseña, línea a línea, qué equipo saldría (`nombre ·
PROTOCOLO · usuario@host:puerto`), qué no se ha entendido (en rojo), qué está
ya en el árbol o repetido dentro de la propia lista (con el camino del que ya
existe) y los avisos sueltos. Cada fila tiene su casilla y su 🗑 para quitarla.
**No se crea nada hasta pulsar ➕ Crear N equipo(s)**; **Cancelar** cierra sin
tocar el árbol.

La lista pegada se acota: como mucho un millón de caracteres, 5000 líneas, 500
equipos y 1000 caracteres por línea; lo que pase de ahí se deja fuera y se
dice.

### Copiar un equipo como orden ssh

Clic derecho en un equipo → **📋 Copiar como orden ssh**. Deja en el
portapapeles la orden que lleva a ese equipo, con lo que herede de su carpeta:
puerto (`-p`) si no es el de siempre, fichero de clave (`-i`), salto (`-J`),
reenvío del agente (`-A`), X11 (`-X`) y los túneles (`-L`, `-R`, `-D`).

```
ssh -p 2222 -i ~/.ssh/clave_produccion ana@10.0.0.1
ssh -J ana@bastion.example.org root@interno
```

Es la operación inversa exacta de la conexión rápida: lo copiado se puede
volver a pegar (en la conexión rápida o en la lista de arriba) y sale el mismo
equipo.

**Nunca lleva la contraseña ni nada del baúl** (ni de KeePass ni de
Bitwarden), y lo dice al copiar; el *camino* del fichero de clave sí va,
porque es una ruta. También avisa de lo que no cabe en una orden `ssh`: una
clave pegada en el baúl, el agente SSH, las órdenes al conectar, el permiso
para los algoritmos SSH antiguos, los saltos encadenados (al volver a pegarla
solo se recupera el primero) o el proxy de salida. Si el equipo no es de SSH
ni de SFTP (RDP, VNC, Telnet, serie, FTP) no copia nada engañoso: avisa de que
no se puede escribir como orden `ssh`.

### Árbol: arrastrar, colores y marcas

- **Arrastrar**: un equipo o una carpeta se lleva con el ratón:
  - a otra carpeta, que se resalta;
  - entre dos elementos, donde una línea marca dónde caerá (sirve también
    para cambiar el orden dentro de una carpeta);
  - al hueco libre de abajo del árbol, que lo deja al final de la raíz.

  Si mantienes el puntero un momento sobre una carpeta cerrada, se abre.
  Cerca del borde de arriba o de abajo, el árbol se desplaza solo. **Escape**
  cancela. Con el buscador en uso no se arrastra. Se guarda y se sincroniza
  igual que **Mover a** (el orden también), con sus mismas reglas:
  - lo de una carpeta compartida y lo que genera una carpeta de inventario
    no se mueve;
  - dentro de esas carpetas no se suelta nada, y al soltar sale el mismo
    aviso;
  - una carpeta no puede ir dentro de sí misma ni de una de sus
    subcarpetas.
- **Colores**: las carpetas con color llevan un cuadrado delante del nombre,
  hueco si el color viene de una carpeta de arriba. Los equipos llevan un
  punto con su color o, si no tienen, con el de la carpeta más cercana que
  tenga uno. Es el mismo color que marca sus pestañas, y las pestañas
  abiertas cambian al momento.
  - Rápido: clic derecho → **Color** → **Rojo**, **Naranja**, **Amarillo**,
    **Verde**, **Azul**, **Morado**, **Gris** o **Sin color**.
  - En la ficha de la carpeta: **✏ Editar carpeta… → Valores para los
    equipos de esta carpeta → Marcar con un color las pestañas de estos
    equipos**.
  - En la ficha del equipo: **Terminal: color de la pestaña, barra y fondo →
    Color propio para su pestaña**; en RDP, VNC, SFTP y FTP, en la sección
    **Color**.
  - En las fichas se puede elegir además cualquier otro color.
  - El color viaja con la sincronización y en las carpetas compartidas.
- **Marcas**: delante del nombre de lo que no es SSH sale una etiqueta
  pequeña con su protocolo (**RDP**, **VNC**, **FTP**, **SFTP**, **Telnet**,
  **Serie**). Los equipos que conectan a través de saltos, propios o de su
  carpeta, llevan **»**.
  - Al pasar el ratón sale «Por salto: bastion ➡ interno», con el camino
    completo, incluidos los saltos que necesita cada salto. Si los saltos son
    de la carpeta, debajo dice de cuál: Saltos de la carpeta «Producción».
  - Las marcas se quitan en **⚙ Ajustes → Apariencia → Árbol de equipos → Marcar en el
    árbol el protocolo y los equipos que conectan por salto**. Este ajuste se
    sincroniza.
- Los nombres de equipos y carpetas que no caben se cortan con «…» y salen
  enteros al pasar el ratón.

### Notas de un equipo

El campo **Notas** de la ficha es para lo que haga falta recordar de un
equipo: quién lo lleva, en qué rack está, a quién avisar antes de reiniciarlo.
No hay que abrir la ficha para leerlas:

- **Al pasar el ratón** por el equipo en el árbol salen las dos primeras
  filas, al final del texto emergente («Notas: …»).
- **En su pestaña**: la cabecera del terminal, del escritorio o del panel de
  SFTP lleva un icono 📃 si el equipo tiene notas. Al pasar el ratón por él se
  leen enteras, con desplazamiento si son largas y con **📋 Copiar**. Si lo
  pulsas se quedan abiertas, y puedes seguir escribiendo en el terminal con
  ellas delante; se cierran al pulsar otra vez el icono, al pulsar fuera o con
  **Escape**. Vale igual en la vista dividida y en una pestaña suelta.
- **📃 Ver notas**, en el menú del equipo en el árbol, las abre en una ventana
  para leerlas, con **✏ Editar…** si la ficha se puede cambiar. Es la forma de
  leer las de los equipos de una carpeta compartida o de inventario. Solo sale
  si hay notas.
- **Al buscar**: las palabras se buscan también en ellas, en el árbol, en las
  vistas guardadas y en las demás listas de equipos. El equipo que sale solo
  por sus notas lo dice: «en las notas».

Se lee siempre la nota que tiene ahora el equipo, aunque la cambies con su
pestaña abierta. Con el [modo presentación](#modo-presentación) no se enseñan:
solo se dice que las hay.

### Favoritos, recientes, etiquetas y vistas guardadas

- **Etiquetas**: en la ficha del equipo, campo **Etiquetas** (separadas por
  comas o espacios: `producción, bbdd`). Debajo se ofrecen como botones
  `#etiqueta` las que ya se usan en el árbol; si estás escribiendo el
  principio de una, solo las que empiezan así. Una etiqueta no lleva
  espacios (pasan a guiones).
- **Etiquetas de carpeta**: en **✏ Editar carpeta… → Valores para los
  equipos de esta carpeta → Etiquetas**. Las llevan todos sus equipos y
  subcarpetas, además de las suyas, y la ficha del equipo muestra «De la
  carpeta “X”: #…». Al pasar el ratón por un equipo del árbol se ven sus
  etiquetas («Etiquetas: #web #producción»), y por una carpeta, las que da
  («Etiquetas para sus equipos: …»).
- **Favoritos**: clic derecho sobre un equipo → **⭐ Añadir a favoritos** /
  **Quitar de favoritos**, o la casilla **⭐ Favorito** de la ficha. Salen
  arriba del árbol en la sección plegable **⭐ Favoritos**, con una ⭐ tras
  el nombre. Doble clic conecta, como en el árbol, y el menú es el mismo.
- **Recientes**: la sección **🕘 Recientes** guarda las 10 últimas
  conexiones, sin repetir y la más reciente primero. Incluye las conexiones
  rápidas (solo el destino, nunca la contraseña), con el menú **Conectar**,
  **➕ Guardar como equipo…** y **Quitar de recientes**. Clic derecho en la
  cabecera: **Vaciar la lista de recientes**. Reabrir las pestañas de la
  última vez no cuenta como reciente.
- **Buscador del árbol**: las palabras sueltas se buscan en el nombre, la
  dirección, el usuario, la carpeta, las etiquetas y las notas; el equipo que
  sale solo por sus notas lleva al lado «en las notas». `#etiqueta` exige esa
  etiqueta entera, propia o heredada de su carpeta. Las condiciones se suman
  (todas deben cumplirse) y dan igual mayúsculas y acentos: `#producción web`.
  Al escribir `#` se ofrecen las etiquetas que completan lo escrito. La ayuda
  está en el botón **?** de al lado: sale al pulsarlo y se quita al pulsar
  fuera.
- **La misma búsqueda en todas partes**: donde se elige un equipo de una lista
  (saltos, túneles, copias programadas, ficheros vigilados, disparadores,
  historial de órdenes y nodo de Proxmox), el desplegable lleva buscador. Se
  escribe nada más abrirlo; las flechas mueven la marca, Intro elige y Escape
  lo cierra. Cada fila enseña el nombre y, en tenue, la carpeta,
  `usuario@equipo` y las etiquetas. Buscan igual el panel izquierdo del
  explorador SFTP, el filtro del panel de estado, **Credencial del baúl** y
  las entradas de KeePass, estas con las etiquetas de la propia base. La
  paleta de órdenes tiene su búsqueda aproximada: no mira en las notas, y con
  `#etiqueta` encuentra los equipos (cada uno enseña las suyas en su línea),
  sus pestañas abiertas y sus túneles.
- **Vistas guardadas** («carpetas dinámicas»): se crean con el botón **💾**
  junto al buscador (guarda la búsqueda en curso) o con clic derecho en el
  hueco libre del árbol → **🔎 Nueva vista…**. Aparecen arriba del árbol
  como «🔎 Nombre (n)» y se rellenan solas con los equipos que cumplen la
  búsqueda, estén en la carpeta que estén (una palabra suelta vale también si
  está en el nombre de la carpeta o en las notas, y el que la cumple solo por
  sus notas lo dice). Las que guardaste con la 0.15 o antes siguen reuniendo
  los mismos equipos que allí, sin mirar en las carpetas ni en las notas, y lo
  dicen al pasar el ratón: se cambia en **✏ Editar vista…**, con la casilla
  **Buscar también en las carpetas y en las notas**. Los equipos no se mueven
  y dentro de una vista no se crea nada. Clic derecho sobre una vista: **🔌
  Conectar con todos (n)…**, **▶ Ejecutar una orden en sus equipos…**, **📊
  Panel de estado**, **✏ Editar vista…** (nombre, búsqueda y dónde busca) y
  **🗑 Eliminar vista…**.
- Las etiquetas, los favoritos y las vistas viajan con la sincronización y
  entran en la copia de seguridad; los recientes son de cada equipo.

### Carpetas que dan valores a sus equipos

Clic derecho sobre una carpeta → **Editar carpeta…** permite definir, para
los equipos que contiene (y los de sus subcarpetas):

- el **usuario** y el **fondo del terminal**, que se aplican a los equipos
  que no tengan el suyo;
- la **autenticación** (con su contraseña o passphrase en el baúl, en una
  credencial guardada del baúl, en KeePass o en Bitwarden) y los
  **saltos**, que usan los equipos que marcan «la de la carpeta» en su ficha
  (los equipos nuevos lo marcan solos);
- las **etiquetas**, que se suman a las de cada equipo;
- **tmux en sus equipos SSH** (véase «tmux: volver a la misma sesión tras un
  corte»);
- el **keepalive** (véase «Mantener viva la conexión (keepalive)»);
- el **permiso para los algoritmos SSH antiguos** (véase «Switches y routers
  antiguos»);
- desactivar la **barra de información** en todos ellos;
- el **color** con el que se marcan sus pestañas y sus filas del árbol.

La ficha de cada equipo indica qué hereda y de qué carpeta. Si una
subcarpeta define un valor, manda sobre el de la carpeta de arriba.

### Carpetas de inventario (Ansible, nubes y Proxmox)

Sus equipos salen de una fuente externa y se actualizan solos. Se crean con
la flecha junto a **📁 Carpeta** → **🗄 De inventario…**, con clic derecho en
el árbol → **🗄 Nueva carpeta de inventario…** (en el hueco libre) o
**🗄 Nueva subcarpeta de inventario…** (en una carpeta), o desde la paleta
(«Nueva carpeta de inventario»).

**Fuentes:**

- **Inventario de Ansible**. GodRemote lee por sí mismo un fichero INI o
  YAML, sin necesitar Ansible. Entiende rangos (`web[01:10]`, `db-[a:c]`,
  `[1:9:2]`), `:children`, `:vars` y las variables de grupo heredadas, con la
  misma precedencia que Ansible.
  - Los grupos pasan a ser subcarpetas y etiquetas: cada equipo aparece una
    sola vez, en su grupo más concreto, y lleva como etiquetas todos sus
    grupos.
  - De las variables se usan `ansible_host`, `ansible_port`, `ansible_user` y
    `ansible_ssh_private_key_file`.
  - Un directorio, un inventario dinámico o la configuración de un plugin se
    leen con `ansible-inventory --list`, si está instalado. Con «Leerlo con
    ansible-inventory» un fichero también se lee así, y entonces cuentan
    `group_vars` y `host_vars`.
- **AWS, Azure y Google Cloud**. Se usa la herramienta oficial, ya instalada y
  con la sesión iniciada en este equipo (`aws ec2 describe-instances`,
  `az vm list -d`, `gcloud compute instances list`). GodRemote no guarda
  credenciales de nube ni habla con sus API.
  - Opciones: perfil y región (AWS), suscripción y grupo de recursos (Azure),
    proyecto (Google Cloud).
  - Se elige la dirección pública o la privada; si una máquina no la tiene,
    se usa la otra. Las máquinas paradas se ven tenues o no se enseñan, a
    elegir.
  - Las etiquetas de la nube pasan a ser etiquetas (`clave=valor`) y las
    máquinas Windows se abren por RDP.
- **Proxmox**. Se lanza `pvesh get /cluster/resources` por SSH en un nodo que
  ya esté en el árbol. Si se pide, la dirección se pregunta al agente
  invitado de cada máquina encendida (y a cada contenedor); si no la da, su
  nombre hace de dirección. Si el nodo rechaza la contraseña guardada, las
  actualizaciones automáticas no la vuelven a enviar, porque podría bloquear la
  cuenta: cámbiala o pulsa **🔄 Actualizar ahora**.

**La ventana** tiene el nombre, la fuente y sus opciones, el **Usuario** de
sus equipos y cada cuánto se actualiza («a mano» o «cada N minutos, mientras
la aplicación esté abierta»), y enseña la orden exacta que se lanza.

- **Estado**: **🔄 Actualizar ahora** está en la ventana, en el menú de la
  carpeta y en la primera línea dentro de ella. Esa línea dice cuándo se
  actualizó y cuántos equipos dio o, en rojo, por qué falló (herramienta no
  instalada, sesión caducada…); con el ratón encima se ven la orden que
  falló y lo que contestó, acotado. Si falla, lo que había se queda.
- **Solo lectura**: sus equipos no se editan, mueven ni borran, y lo que se
  meta dentro a mano sale a la carpeta de arriba. Sí se conectan, se abren por
  SFTP, se leen sus notas (**📃 Ver notas**), se marcan como favoritos y se
  **duplican** (la copia va junto a la carpeta y ya es tuya). La carpeta en sí
  es tuya: **✏ Editar carpeta…** (o **Valores para sus equipos…**) le da
  usuario, autenticación, saltos, color…, y se mueve y se elimina. **🔌
  Conectar con todos (n)…**, **▶ Ejecutar una orden en sus equipos…** y **📊
  Panel de estado** funcionan como en cualquier carpeta.
- **Identidad estable**: el identificador sale de la fuente (id de la
  instancia, nombre en el inventario), así que las contraseñas guardadas,
  los favoritos y los recientes sobreviven a cada actualización. Si un
  equipo desaparece de la fuente, sus pestañas abiertas siguen funcionando
  (se avisa), pero no se reabren al arrancar.
- **Sincronización, carpetas compartidas y copia**: se sincroniza la
  definición, no los equipos: cada equipo tuyo la rellena preguntando a su
  fuente, con los mismos identificadores. Una carpeta de inventario no se
  publica (al intentarlo se dice por qué), y si está dentro de una carpeta
  que se publica, se deja fuera y se avisa. La copia de seguridad lleva la
  definición, porque va en `sessions.json`.

### Túneles, salto y X11

En el editor de una sesión:

- **Saltos (bastiones SSH)**: añade, en orden, las sesiones SSH del árbol por
  las que hay que pasar (la lista lleva buscador). Se conecta a la primera,
  desde ella a la segunda, y así hasta el destino; el editor muestra el camino
  resultante. Si un salto necesita a su vez otros, se intercalan solos. Está
  disponible para SSH, SFTP, Telnet, VNC y RDP integrado (no con el cliente
  RDP externo).
- **X11**: marca «Reenviar aplicaciones gráficas (X11)» para que las
  aplicaciones gráficas que lances en ese equipo se vean aquí, en el servidor
  X integrado o en el del sistema (véase «Servidor X integrado»).
- **Túneles**: tipo, dirección y puerto de escucha, y destino. La cabecera del
  terminal muestra cuántos están activos. Estos túneles viven mientras viva el
  terminal de la sesión o alguna consola abierta por su misma conexión (**🗗
  Otra consola aquí**).
- **Reenviar el agente SSH**: como `ssh -A`. Las claves de tu agente
  (OpenSSH en Linux, macOS y Windows; en Windows, también Pageant; o el de un
  gestor de contraseñas, véase «Más formas de autenticarse por SSH») quedan
  disponibles en ese equipo para saltar desde él a otros con `ssh` o `git`,
  sin copiar ninguna clave.

### Más formas de autenticarse por SSH

Además de la contraseña y la clave privada:

- **Certificados OpenSSH**: con «Clave privada», si junto a la clave hay un
  `<clave>-cert.pub` (lo que deja `ssh-keygen -s`), se presenta el
  certificado al servidor, como hace OpenSSH. El campo «certificado» del
  editor permite indicar otro fichero y resume el que se va a usar
  (identidad, usuarios para los que vale y validez). Si el servidor no lo
  acepta, o está caducado, se prueba la clave sola, y el aviso o el error
  dicen qué pasó: caducado, de otra clave, el usuario no está entre sus
  principales, o autoridad en la que el servidor no confía. **🔑 Claves**
  muestra de cada certificado la identidad, los principales, la validez y
  la autoridad que lo firmó, y marca en rojo los caducados. Importar o
  borrar una clave se lleva su certificado. Los certificados cargados en el
  agente también se ofrecen.
- **Segundo factor (TOTP)**: en el editor del equipo, «Segundo factor»
  admite el secreto TOTP en base32 o la dirección `otpauth://…` del código
  QR (SHA-1/256/512, de 6 a 8 cifras, cualquier periodo). Se guarda cifrado
  en el baúl, nunca en claro. Con el baúl abierto el editor enseña el código
  actual, lo que le queda y un botón para copiarlo. Con «Rellenar el código
  solo al conectar» (se marca al escribir un secreto), cuando el servidor
  pide un código de verificación por keyboard-interactive GodRemote lo
  contesta. Con el baúl bloqueado, o si el servidor no acepta el código, se
  pregunta como siempre. Vale tanto si el servidor pide contraseña y código
  juntos (PAM) como en dos pasos (con `AuthenticationMethods` en
  `publickey,keyboard-interactive` o `password,keyboard-interactive`).
  Nunca se envía dos veces el mismo código: si acabas de abrir otra conexión
  al mismo equipo, se espera al siguiente.
- **Agente SSH y Pageant**: «Agente SSH» usa el agente de OpenSSH y, en
  Windows, también Pageant (PuTTY). **⚙ Ajustes → Conexiones → Agente SSH**
  (solo aparece en Windows) elige entre automático (OpenSSH y, si no está o
  no tiene claves, Pageant), solo OpenSSH o solo Pageant. El reenvío del
  agente (`ssh -A`) usa el mismo. **🔑 Claves** lista lo que hay cargado en
  el agente. Lo de Pageant compila para Windows, pero no se ha ejecutado
  (véase «Limitaciones conocidas»).
- **Agente SSH de un gestor de contraseñas**: **⚙ Ajustes → Conexiones → Ruta
  del agente SSH** es el socket (en Windows, la tubería) que se usa en lugar
  de `SSH_AUTH_SOCK` o de la tubería de OpenSSH. Vale para «Agente SSH» y
  para «Reenviar el agente SSH».
  - **Elegir…** propone **El habitual (vacío)** y las rutas conocidas de
    este sistema: en Linux, Bitwarden (`~/.bitwarden-ssh-agent.sock`, y las
    de Flatpak y Snap) y 1Password (`~/.1password/agent.sock`); en macOS,
    Bitwarden (también el de la App Store) y 1Password
    (`~/Library/Group Containers/2BUA8C4S2C.com.1password/t/agent.sock`). En
    Windows los dos ocupan la tubería de OpenSSH (hay que parar antes el
    servicio `ssh-agent`), así que la ruta puede quedarse vacía.
  - KeePassXC carga sus claves en el agente del sistema: con él no hay que
    cambiar nada.
  - `~` es la carpeta personal. En Linux y macOS se avisa si en la ruta no
    hay nada. Es de cada máquina: no se sincroniza.
- **Llaves de seguridad FIDO2** (`ed25519-sk`, `ecdsa-sk`): se usan a través
  del agente SSH; `ssh-add` las carga y el agente pide la firma a la llave.
  Con «Agente SSH» no hay que hacer nada más. También se puede elegir el
  fichero de la llave como «Clave privada»: GodRemote busca esa clave en el
  agente. Antes de firmar avisa de que hay que tocar la llave. **🔑 Claves**
  las marca como «llave de seguridad».

### Cuando un servidor cambia de clave

La primera vez que te conectas a un servidor se guarda su clave, y en cada
conexión se comprueba que sigue siendo la misma. Si un día enseña otra, la
conexión **se para antes de enviar nada** y GodRemote te pregunta, con:

- el equipo (y, si es un salto, que lo es);
- la huella **guardada** y la **recibida**, una debajo de otra;
- lo que puede estar pasando: que el equipo se haya reinstalado o haya
  cambiado de clave, o que alguien se esté haciendo pasar por él.

**Cancelar** lo deja todo como estaba, y es también lo que hacen Intro y
Escape. **Sustituir y conectar** guarda la clave nueva y conecta; durante el
primer segundo no hace caso, para que no lo pulse un doble clic de más. No hay
«aceptar siempre». Antes de sustituirla, confirma la huella recibida con quien
administra el servidor; si no esperabas el cambio, cancela.

- **Solo te pregunta por lo que acabas de abrir tú.** Una reconexión
  automática, el panel de estado, las copias programadas, los ficheros
  vigilados, los túneles y las pestañas que se abren al arrancar, los
  inventarios y la orden en varios equipos no preguntan: fallan, dicen por qué
  y no insisten. Conéctate a ese equipo a mano y decide ahí.
- **En `known_hosts` solo cambia lo de ese servidor.** Es el fichero que
  también usa el `ssh` del sistema: el resto queda igual, y antes se guarda
  una copia al lado, `known_hosts.old`. De ese servidor dejan de valer **todas
  las claves que hubiera**, también las de otros tipos, como con
  `ssh-keygen -R`: quien se quedara con una vieja podría seguir haciéndose
  pasar por él. Si la línea llevaba varios nombres (`web1,10.0.0.5 …`), el
  cambio es solo para el nombre con el que te has conectado; los demás
  conservan la suya, porque de ellos no se ha comprobado nada.
- Si el fichero no se puede escribir, lo dice y no conecta. Una clave marcada
  como `@revoked` no se puede aceptar.
- En **RDP integrado** y **FTPS** (edición completa) la pregunta es la misma,
  con la huella del certificado.
- Con el **modo presentación** se tapan el nombre y la dirección; las huellas
  no, que hay que compararlas.

### Proxy de salida

Si la red no deja salir directamente, **⚙ Ajustes → Conexiones → Proxy de salida** hace
que la primera conexión hacia cada equipo pase por un proxy **HTTP**
(`CONNECT`) o **SOCKS5**, con usuario y contraseña si los pide (la
contraseña se guarda en el baúl). Vale para SSH, SFTP, Telnet, VNC y RDP
integrado, para el primer salto de una cadena y para los túneles del gestor.

- Las direcciones de este mismo equipo (`localhost`, `127.0.0.1`) nunca
  pasan por el proxy.
- **Sin proxy para** admite excepciones separadas por comas: un nombre, un
  final de dominio (`.interno`) o un comienzo de dirección (`10.`).
- Cada equipo puede pedir conexión directa en su ficha (Avanzado).
- El nombre del equipo lo resuelve el proxy, no este equipo.

### Perfiles de red

Un **perfil de red** guarda en bloque lo que cambia según dónde estés: el
**proxy de salida**, los **saltos por defecto** y el **agente SSH**. Se crean
en **⚙ Ajustes → Conexiones → Perfiles de red → 🌐 Perfiles de red…** y se
cambia de uno a otro en un clic, ahí o en el trocito `🌐` de la **barra de
estado** (que solo aparece cuando hay algún perfil).

- Lo que un equipo tenga en su **ficha** manda sobre el perfil, y lo que
  herede de su **carpeta** también: el perfil solo rellena lo que nadie dice.
  La ficha cuenta de dónde salen sus saltos, y los ajustes avisan cuando el
  proxy lo pone un perfil.
- Al cambiar de perfil, **las conexiones abiertas no se tocan**: vale para las
  siguientes, y se dice.
- La **contraseña del proxy** de cada perfil va al baúl, nunca al fichero de
  ajustes.
- Cada perfil puede llevarse una **vista guardada** al buscador del árbol,
  para ver solo los equipos que hacen falta en ese sitio.
- **Elegir el perfil solo** (apagado de fábrica): GodRemote mira la
  configuración de *esta* máquina —sufijos DNS, nombre de la red inalámbrica y
  si resuelven los nombres que indique cada perfil— y activa el que cuadre.
  **No explora la red.** Lo que elijas a mano manda hasta que pidas
  **🔄 Reconocer la red**.
- Los perfiles se **sincronizan**; cuál está activo y si se detecta solo son
  de cada equipo, porque dicen dónde está esa máquina.

### Servidor X integrado

GodRemote trae su propio servidor X, escrito en Rust: no hay que instalar
ni arrancar nada aparte. En **⚙ Ajustes → Escritorio remoto y X11 → Aplicaciones gráficas (X11)** se
elige entre el **servidor X integrado** (por defecto en Windows) y el **del
sistema** (por defecto en Linux y macOS: el escritorio, VcXsrv, Xming,
XQuartz…).

Con el integrado:

- Conecta a un equipo SSH que tenga marcado el reenvío X11 y lanza una
  aplicación gráfica desde su terminal (`xterm &`, `xclock &`…). El servidor
  arranca con la primera aplicación y se abre la pestaña **Servidor X**, con
  todas las ventanas dentro.
- Cada ventana lleva su barra de título: se mueve arrastrándola, se
  redimensiona por cualquier borde o esquina, se **maximiza** con su botón o
  con doble clic en la barra (y se restaura igual), se trae al frente con un
  clic y se cierra con su aspa. Los diálogos salen centrados sobre su
  ventana. El teclado va a la ventana que tiene el foco; el ratón, a la que
  está debajo.
- El botón de **minimizar** de la barra deja la ventana como una ficha en
  una tira al pie de la pantalla X, y vuelve con un clic. También se atiende
  a las aplicaciones que se minimizan o se restauran solas. Las ventanas
  maximizadas dejan sitio a la tira.
- El **puntero** es el que pide la aplicación, y encima de la pantalla X se
  ve uno solo: tanto las formas conocidas (texto, mano, espera,
  redimensionar…) como los punteros de imagen y los animados se le entregan
  al sistema para que sean su puntero. Con **cada aplicación en su
  ventana**, los de imagen se dibujan encima escondiendo el del sistema.
  Sobre los bordes de las ventanas aparece el de redimensionar.
- La pantalla se ajusta sola al tamaño de la pestaña, y las ventanas
  maximizadas la siguen.
- El portapapeles va en los dos sentidos: lo que selecciones en una
  aplicación llega al portapapeles local, y el portapapeles local se
  entrega a las aplicaciones al entrar en la pestaña. Dentro se pega como
  en X: con el botón central o, en `xterm`, con `Mayús+Insert`.
- Cerrar la pestaña **para el servidor** y cierra las aplicaciones que
  tuviera; vuelve a arrancar solo con la siguiente.
- **Aceptar también programas de este equipo** hace que escuche en
  `127.0.0.1`; la pestaña muestra el `DISPLAY` que hay que usar (por ejemplo,
  desde WSL o desde un terminal local).
- **Cada aplicación en su ventana** (experimental): en **⚙ Ajustes →
  Escritorio remoto y X11 → Aplicaciones gráficas (X11) → Aplicaciones** se elige «en una pestaña»
  (por defecto) o «cada una en su ventana». Con lo segundo, cada ventana de
  las aplicaciones remotas sale como una ventana más del sistema, con su
  título y su marco: se mueve, se redimensiona y se cierra como cualquier
  otra, y los menús y listas desplegables salen en su sitio. La pestaña
  **Servidor X** sigue ahí como mando: cerrarla para el servidor y cierra
  las aplicaciones. El cambio vale para la próxima vez que arranque el
  servidor. Solo se ha probado en Linux con X11; en Wayland no está
  disponible y las aplicaciones siguen en la pestaña.

El servidor entiende el protocolo X11 básico (*core*: ventanas, dibujo,
fuentes, colores, teclado, ratón y selecciones) y las extensiones que piden
las aplicaciones actuales: **RENDER** (composición con transparencia y texto
suavizado: la usan GTK, Xft y Java), **SHAPE** (ventanas con forma),
**RANDR** (para que sepan el tamaño de la pantalla y cuándo cambia),
**XKEYBOARD** (XKB: el mapa y el estado del teclado) y **XInput 2.0**
(teclado y ratón como dispositivos). Con las dos últimas arrancan las
aplicaciones **GTK 4**.

A las aplicaciones GTK 4 conviene lanzarlas con `GSK_RENDERER=cairo` (por
ejemplo, `GSK_RENDERER=cairo gtk4-demo &`): sin ello pintan con OpenGL por
software, mandan la ventana entera en cada fotograma y, al maximizar o
redimensionar, pueden dejar zonas sin pintar.

| Aplicaciones | Estado |
|--------------|--------|
| Clásicas (`xterm` —también con `-fa`—, `xclock`, `xcalc`, `xeyes`, `xlogo`, `xmessage`, `xfontsel`, `xev`) y utilidades (`xdpyinfo`, `xprop`, `xwininfo`, `xlsfonts`, `xrandr`, `wmctrl`) | Probadas |
| `xdotool` | Encuentra e inspecciona ventanas; no puede teclear ni pulsar (falta XTEST) |
| **GTK 3** | Probada: teclado (con Ñ y €), ratón, menús, portapapeles en los dos sentidos |
| **GTK 4** | Probada (`zenity` y `gtk4-widget-factory`; `gtk4-demo`, solo a ojo): teclado (con Ñ y €), ratón, menús emergentes y rueda; mejor con `GSK_RENDERER=cairo` |
| **Qt 5** | Probada: teclado, ratón, portapapeles, y minimizarse y volver |
| **Tk**, **Motif** | Probadas: botones, menús, diálogos y tecleo |
| **Java (Swing)** | Probada: botones y tecleo; el texto sale sin suavizar |
| Qt 6, navegadores (Chromium, Electron, Firefox), LibreOffice | Sin probar |
| Lo que necesite OpenGL (GLX) | No funciona |

Para lo que no funcione aquí sigue estando el servidor X del sistema.

Las aplicaciones remotas no son de fiar, y el servidor está hecho contando
con ello: una petición mal formada no puede tumbar GodRemote (como mucho se
expulsa a la aplicación que la envía) y la memoria que puede hacerle
reservar está acotada.

### RDP integrado: tamaño, teclado, ficheros y sonido

- **Puntero**: encima del escritorio remoto se ve un solo puntero, el que
  pide el servidor. No se dibuja dentro de la imagen: se le entrega al
  sistema para que sea su puntero, con la misma forma y el mismo punto de
  agarre, así que es el puntero del ordenador el que cambia de aspecto. Al
  salir de la imagen, al cambiar de pestaña, al perder el foco la ventana y
  al cerrar la sesión vuelve el de siempre.
- **Cambio de tamaño en caliente**: en la ficha RDP, con «Usar el tamaño de
  la pestaña», la opción **Ajustar el escritorio al tamaño de la pestaña**
  (activada de fábrica) hace que, al cambiar el tamaño de la ventana o de la
  pestaña, GodRemote pida al servidor un escritorio de ese tamaño sin
  reconectar (canal «Display Control»). Espera a que el tamaño deje de
  cambiar (0,35 s) y lo ajusta a lo que admite el protocolo: de 200 a
  8192 píxeles por lado, ancho múltiplo de 4, siempre redondeando hacia
  abajo. Si el servidor no lo admite, o concede otro tamaño, la imagen se
  escala como antes.
- **Teclado**: el cliente integrado anuncia al equipo remoto la distribución
  de teclado de este equipo y teclea el texto con ella.
  - De dónde la saca: en Windows, la de la ventana; en Linux, la de GNOME,
    KDE, XKB, `localectl` o la configuración del sistema; en macOS, la
    fuente de entrada; si no se sabe, la del idioma.
  - La ñ, la ç, lo que va con AltGr (`@ # € [ ] { } \ |`) y los signos
    llegan como en este equipo. Las vocales con tilde (de tecla muerta) y lo
    que no tiene tecla propia viajan como caracteres Unicode.
  - Los atajos (`Ctrl+C`, `Ctrl+V`, `Ctrl+Z`, `Alt+letra`) usan la tecla de
    esa letra en la distribución.
  - En **⚙ Ajustes → Escritorio remoto y X11 → Escritorio remoto (RDP) y librería SSH → Distribución
    de teclado para RDP** se elige otra para todos los equipos; de fábrica es
    **La de este equipo**. Es de cada máquina: no se sincroniza.
  - En la ficha de cada equipo RDP, fila **Teclado**, se elige una para ese
    equipo: **La de los ajustes** (de fábrica), **La de este equipo** o una
    de la lista.
  - Tienen tabla propia: español (España y Latinoamérica), inglés (EE. UU. y
    Reino Unido), francés, alemán, italiano y portugués (Portugal y Brasil).
    Cualquier otra se anuncia igual y su texto va entero como Unicode.
  - La cabecera de la pestaña enseña la distribución anunciada (**⌨ ES**).
  - Si en el remoto sale otra cosa de lo que tecleas, su sesión usa otra
    distribución: elígela en la ficha del equipo.
- **Ficheros por el portapapeles** (con «Compartir portapapeles», si el
  servidor lo admite):
  - *Del remoto a este equipo*: al copiar ficheros o carpetas en el remoto,
    la cabecera de la pestaña ofrece **⬇ Guardar los N ficheros copiados en
    el equipo remoto…**. Se elige la carpeta de destino; si alguno ya existe,
    se pregunta: **Sustituir**, **Omitir** o **Cancelar**. El progreso sale
    en la cabecera, con **⏹ Cancelar**, y lo que quede a medias se borra.
  - *De este equipo al remoto*: el botón **⬆ Copiar ficheros al portapapeles
    remoto…**, o soltar ficheros y carpetas sobre la pestaña. Después se
    pegan en el remoto con Ctrl+V (por ejemplo, en el Explorador de
    Windows), aunque en el portapapeles de este equipo no haya texto. Un
    Ctrl+V pulsado justo al soltarlos espera a que el remoto los tenga. Un
    texto copiado aquí después de ofrecerlos los sustituye en el
    portapapeles remoto. Dos ficheros con el mismo nombre se renombran
    («nombre (2).ext»).
  - Si en la cabecera no caben los textos completos, los botones pasan a
    **⬇ Guardar N ficheros…** y **⬆ Copiar ficheros…**, con el texto entero
    en la ayuda. La cabecera nunca pasa a dos líneas, porque eso cambiaría el
    tamaño de la pestaña y, con él, el del escritorio remoto. Si aun así no
    cabe, deja de verse el tamaño del escritorio y se recorta el nombre del
    equipo.
- **Sonido**: **Reproducir el sonido del equipo remoto**, en la ficha RDP
  (desactivada de fábrica), lo saca por la salida de audio de este equipo.
  Si no hay salida, se avisa una vez en la cabecera («🔇 Sin sonido: …») y
  la sesión sigue sin sonido. En Windows Server, el servicio «Audio de
  Windows» tiene que estar en marcha.
- **Para depurar**: `GODREMOTE_RDP_TRACE=1` anota los pasos del protocolo,
  sin credenciales, y la distribución de teclado anunciada. De los ficheros
  que se suben anota, sin nombres ni contenido: cada oferta (cuántos
  ficheros y cuánto ocupan), los bloqueos del remoto y, de cada fichero que
  pide, el tamaño, el primer y el último trozo y los errores con su motivo.
  `GODREMOTE_RDP_SONIDO_WAV=fichero.wav` guarda el sonido en ese fichero en
  vez de reproducirlo.

### Gestor de túneles

**🔀 Túneles**, en la barra superior, guarda túneles que no dependen de
ningún terminal. Cada uno tiene un nombre, el equipo SSH del árbol por el que
pasa (con sus saltos y su autenticación, heredada o propia), el tipo (`-L`,
`-R` o `-D`), dónde escucha y a dónde lleva.

- **▶ Iniciar** abre una conexión SSH solo para ese túnel; **⏹ Detener** la
  cierra. El botón de la barra muestra cuántos hay en marcha, en verde, o en
  rojo si alguno ha fallado.
- **Iniciarlo al abrir GodRemote** lo arranca solo (después de desbloquear el
  baúl, para no pedir contraseñas que ya están guardadas).
- Si la conexión se cae, el túnel se vuelve a levantar solo con las mismas
  esperas y el mismo límite de intentos que los terminales (**⚙ Ajustes →
  Conexiones**).
- Los túneles se guardan en `tunnels.json` y entran en la copia de seguridad.

**El túnel a mano, en la barra de estado.** A la izquierda de la barra de
abajo del todo (la que a la derecha dice cómo está el baúl) sale siempre un
túnel del gestor, con su nombre y su estado —**Detenido**, **Iniciando…**,
**En marcha**, **Fallido** o **Reconectando…**— con los mismos colores que
el gestor.

- **Pulsarlo** lo inicia si está parado y lo detiene si está en marcha.
- Con el **botón derecho**: **▶ Iniciar** / **⏹ Detener**, **⭐ Fijar en la
  barra** (o **Quitar de la barra**) y **🔀 Gestor de túneles…**.
- Qué túnel sale: el **favorito**, si hay uno; si no, el que esté en marcha;
  si hay varios, **🔀 N túneles en marcha**, que abre el gestor; si no hay
  ninguno en marcha, un discreto **🔀 Túneles**; y si no hay túneles
  guardados, nada.
- El **favorito** se marca con la casilla **⭐ Favorito** de la ficha del
  túnel, y en la lista sale una **⭐** junto a su nombre. Solo uno puede
  serlo. Se guarda en `tunnels.json` (`favorito`) y los ficheros de
  versiones anteriores se leen igual, sin favorito.
- Con la ventana estrecha, el nombre del túnel se recorta antes de empujar
  nada de lo que hay a la derecha.

**Los avisos, por turnos.** Esa misma esquina es donde salen los avisos de
la aplicación. Cada aviso ocupa el sitio del túnel unos segundos y luego el
túnel vuelve: 6 segundos los normales y 15 los errores, o 3 cada uno
mientras haya otros esperando turno, para que una ráfaga no deje la barra
ocupada un minuto. No se pierde ninguno ni se queda pegado.

### Panel de actividad

GodRemote hace cosas por su cuenta en muchos sitios a la vez, y cada una
tenía su propia ventana. **⏱ Actividad** las reúne todas en una sola lista:
lo que está en marcha, lo que acaba de terminar y lo que ha fallado, con
poder pararlo e ir a donde está.

Se abre desde **🛠 Herramientas → ⏱ Actividad…** (que de paso dice cuántas
cosas hay en marcha), desde la paleta de órdenes, con **Ctrl+Mayús+A** o
pulsando el contador de la barra de estado.

**Qué cuenta.** Todo lo que ya hacía, sin cambiar nada de ello:

- **Transferencias del explorador** (SFTP y FTP), incluidas las de servidor
  a servidor y las sincronizaciones de carpetas, con su progreso. Las que
  se lanzan de una vez —una selección, cien ficheros de una
  sincronización— van en **una sola fila** con su contador («⬆ 12
  ficheros») y la suma de su progreso, para que una ráfaga no llene la
  lista.
- **Lo que se suelta sobre la pestaña de un terminal** y se está subiendo.
- **Túneles** del gestor (locales, remotos y dinámicos): iniciando, en
  marcha, reconectando o fallidos.
- **Navegadores tunelizados** abiertos.
- **Ficheros seguidos** (📜) y las **miradas a los ficheros vigilados**
  (👁), con el último problema de cada uno.
- **Copias programadas de carpetas**: la pasada que esté en marcha, con lo
  que lleva copiado, y el fallo de la última pasada hasta que se vea.
- **El panel de estado** mientras vigila, con cuántos equipos vigila y
  cuántas comprobaciones están en fallo.
- **Conectar con todos** los equipos de una carpeta: cuántos han acabado, con
  cuáles está y, al terminar, cuáles no han entrado.
- La **orden en los equipos de una carpeta** (cuántos han terminado y
  cuántos dieron error) y la **difusión** del terminal, mientras está
  encendida.
- La **descarga de una versión nueva** de GodRemote, con su progreso.

**Cada fila** dice qué es, de qué equipo, desde cuándo y cómo va, y ofrece:

- **⏹ Parar**, solo si de verdad se puede parar: cancelar una
  transferencia, detener un túnel, cerrar un navegador, dejar de seguir un
  fichero, cancelar una pasada de copia, dejar de vigilar con el panel de
  estado, interrumpir lo que quede de una orden en varios equipos, no seguir
  conectando con los que faltan, dejar de descargar una versión nueva o apagar
  la difusión. Lo hace por el mismo camino que su propia ventana: una
  transferencia cancelada a medias queda igual que cancelándola en el
  explorador.
- **➡ Ir** a donde está: su pestaña, su ventana o sus ajustes.
- **🗙** para quitar de la lista algo que ya terminó.

**Qué se queda y qué no.** Lo que acaba bien se va solo al minuto; lo que
falla se queda hasta que lo quites (con 🗙 o con **🗑 Limpiar lo
terminado**), para que un fallo de madrugada siga ahí por la mañana. La
casilla **Solo lo que corre** deja a la vista nada más lo que está en
marcha. Nada de esto se guarda en disco: al cerrar GodRemote no queda nada
en marcha que contar.

**En la barra de estado**, a la derecha, un contador: **⏱ 3 en marcha** en
verde, **⏱ 2 con fallo** en rojo, o los dos. Al pulsarlo se abre el panel.
Si no hay nada que contar, no ocupa sitio.

**La lista no enseña secretos**: el nombre del equipo, el fichero y el
estado, y nada más. La orden que se está ejecutando en varios equipos no
sale (podría llevar una contraseña) ni lo que muestra el terminal, y las
rutas y los mensajes que vienen del servidor se limpian y se recortan antes
de enseñarlos. Con el modo presentación puesto, el panel sale tapado como
el resto de la interfaz.

### Navegador tunelizado por el servidor

**🌐 Navegador** abre el navegador que ya tengas instalado (Chromium, Google
Chrome, Microsoft Edge o Brave) con **todo su tráfico saliendo por la
conexión SSH del equipo elegido**. En esa ventana, `localhost` es el del
servidor: escribe `localhost:8006` y sale su Proxmox, `localhost:9090` y sale
su Cockpit, o el nombre interno y el puerto que quieras. No hay que
configurar nada, ni en el navegador ni en el servidor. GodRemote no instala
ni descarga ningún navegador.

Está en:

- el menú del botón derecho de un equipo SSH del árbol;
- el menú del botón derecho de su pestaña de terminal y el del propio
  terminal, junto a **📂 Abrir SFTP**;
- un clic en una dirección del propio servidor (`http://localhost:3000`…) en
  su terminal, y **🌐 Abrir por este servidor** en el menú del botón derecho de
  cualquier otra (si el navegador de ese equipo ya está abierto, sale en otra
  pestaña);
- la paleta de órdenes (`Ctrl+Mayús+P`): «Navegador del equipo de este
  terminal»;
- **⚙ Ajustes → Teclado y ratón**, como acción **🌐 Navegador del equipo**,
  para ponerle un atajo (de fábrica no tiene) o meterla en la barra de
  arriba desde **⚙ Ajustes → Menú**.

Al activarla, GodRemote reutiliza la conexión SSH del terminal de ese equipo
si sigue viva (y si no, conecta como siempre, con su baúl, sus saltos y su
proxy), levanta un **proxy SOCKS5 en 127.0.0.1 y un puerto libre** sobre esa
conexión y lanza el navegador contra él. Los nombres los resuelve el
servidor, no tu equipo.

Mientras está abierto se ve y se cierra desde la cabecera del terminal de ese
equipo, donde el botón pasa a **🌐 Navegador ⏹** en verde (al pasar el ratón
dice el puerto), y desde **🔀 Túneles → 🌐 Navegadores abiertos**, con el
equipo, su puerto y un **⏹**. Se cierra solo al cerrar su ventana, al cerrar
la pestaña de la que salió (salvo que quede otro terminal de ese equipo
conectado), al perderse la conexión y al salir de GodRemote; su túnel se va
con él. El perfil del navegador de una **conexión temporal** se borra al
cerrar la última pestaña de esa conexión, y también al salir de GodRemote. Si
lo abriste desde la ventana de contenedores con sus pestañas ya cerradas, se
borra al cerrar el navegador; y si GodRemote acabó de mala manera, al volver a
abrir GodRemote. Puedes tener varios equipos a la vez, cada uno con su ventana
y su puerto.

**Página de inicio por equipo**: en la ficha del equipo, **Navegador
tunelizado → Navegador: página de inicio**. Vacía (lo de fábrica), la ventana
se abre en blanco y escribes tú la dirección. Solo se admiten `http://` y
`https://`.

**⚙ Ajustes → Conexiones → Navegador tunelizado** (de cada máquina: no se
sincroniza):

- **Navegador**: la ruta, o el nombre si está en el PATH; vacío, el primero
  que se encuentre. **📂** para elegirlo y **Comprobar** para ver cuál se
  usará y su versión.
- **Ventana limpia, sin barra de direcciones**: apagada de fábrica; solo tiene
  efecto en los equipos que tengan página de inicio puesta, y la ventana que
  se abre al pulsar un enlace lleva siempre su barra.
- **🗑 Borrar los perfiles guardados**, con cuántos equipos tienen perfil. En
  la ficha de cada equipo está **🗑 Borrar el perfil del navegador**.
- **Ver y elegir los perfiles** abre la lista, con una fila por perfil: el
  **nombre del equipo** al que pertenece, lo que ocupa en disco, cuándo se
  usó y su propio **🗑**. Los perfiles de equipos que ya no están en el
  árbol salen marcados como **huérfano**, que son los que interesa limpiar.
  El perfil de un navegador abierto no se puede borrar: lo dice en vez de
  fallar.

Si no se encuentra ningún navegador se dice qué instalar, con un botón
**Descargar Chromium**, y no queda ningún túnel abierto.

GodRemote **no intercepta ni modifica las peticiones**, y no mira qué puertos
tiene abiertos el servidor: solo abre el navegador ya configurado.

### Barra de información del servidor

Bajo cada terminal SSH hay una barra con el estado del servidor. El engranaje
de la propia barra (o **⚙ Ajustes → Barra del servidor → Elegir qué muestra…**) abre
sus ajustes:

- **Qué se muestra y en qué orden**: nombre de la sesión, nombre del servidor,
  usuario y dirección, direcciones IP, sistema operativo, kernel, tiempo
  encendido, carga media, uso de CPU, memoria, intercambio, espacio libre en
  disco, tráfico de red, usuarios conectados, procesos y hora del servidor.
- **Discos**: las rutas cuyo espacio libre interesa (`/, /home, /var`).
- **Actualizar cada** tantos segundos, barritas de uso, y a partir de qué
  porcentaje un valor se pinta en color de aviso o de error.

**Una configuración por equipo.** Lo que se cambia desde el **⚙** de la
barra de un equipo vale solo para ese equipo. Los equipos sin la suya usan
la de su carpeta, y si tampoco la hay, la general de **⚙ Ajustes**. Esa
ventana avisa de que es la general y cuenta cuántos equipos y carpetas
tienen la suya.

- Abajo, en la ventana del **⚙** de la barra:
  - **Guardar solo para este equipo** (lo normal).
  - **Guardar para la carpeta «X»**: para los equipos de la carpeta y de
    sus subcarpetas que no tengan la suya.
  - **Aplicar a todos los equipos**: la escribe en la general, y este
    equipo deja la suya.
  - **Volver a la general** (o **Volver a la de la carpeta «X»**) y
    **Cancelar**.
- Clic derecho sobre el **⚙**: **Configurar la barra de este equipo…**,
  **Volver a la general** y **Configuración general…**.
- Cuando una barra no usa la general, su **⚙** sale del color de los
  enlaces y con un punto. Su ayuda dice si es propia o de qué carpeta
  viene.
- En la ficha del equipo, la sección **Barra del servidor** elige entre
  **Usar la general** (o **Usar la de la carpeta «X»**) y **Propia de este
  equipo**. En la ficha de la carpeta, la casilla **Configuración de la
  barra del servidor para estos equipos**.
- Los cambios llegan enseguida a las barras abiertas: la consulta se
  relanza sin reconectar el terminal.

**Avisos a la vista.** Lo que pasa del color de aviso (naranja) o del de
error (rojo) sale **al final de la barra, a la derecha**, por ejemplo
«⚠ /home:95% /:80% +3».

- Se enseñan **como mucho los dos más urgentes** y el resto se cuentan en
  **«+N»** (también lo que no quepa por ancho). Va primero lo rojo y luego
  de mayor a menor. El triángulo tiene una ayuda que lo lista todo; el
  «+N», la de los que no se enseñan.
- Pulsar un aviso abre su panel de detalle (discos, CPU, memoria…).
- Entran la CPU (si lleva unos 15 segundos por encima), la memoria, el
  intercambio, la carga y los discos de la lista, siempre que la barra los
  muestre.
- Con **También de los demás discos montados**, avisa además de discos que
  no están en la lista. Se repasan todos más o menos una vez por minuto, sin
  contar lo que no son discos (tmpfs, overlay, squashfs, solo lectura…).
- Las dos opciones están en la fila **Avisos a la vista** de la ventana de
  la barra; la casilla se llama **Resumirlos al final de la barra**.
- El resumen no encoge mientras avise de lo mismo, para que la barra no
  salte de ancho en cada muestra. Los montajes largos se recortan por
  delante («…/lib/mysql:95%»).

Los datos se piden por un canal aparte de la misma conexión SSH: no se
escribe nada en tu terminal ni se abre otra conexión. Hace falta que el
servidor tenga una shell POSIX (`sh`); el uso de CPU, memoria y red sale de
`/proc`, así que en sistemas que no son Linux solo aparecen el nombre, el
sistema y el disco. En equipos donde no proceda (routers, conmutadores) se
desactiva en la ficha de la sesión, en «Terminal: color de la pestaña, barra
y fondo».

**Detalle de cada dato.** Con la conexión establecida, pulsa cualquier dato
de la barra y se abre encima un panel que apunta a él con una flecha. Se
actualiza con cada muestra y se cierra al pulsar fuera, con Escape, al pulsar
otra vez el mismo dato o al cambiar de pestaña.

- **Disco**: tabla con todos los sistemas de ficheros montados.
  - Columnas: montaje, uso (%) con los colores de aviso y de error de la
    barra, usado, libre, total, dispositivo y tipo («(ro)» si es de solo
    lectura).
  - Pulsar el título de una columna la ordena; otra vez, al revés.
  - La caja **🔍 Filtrar…** deja solo los que lleven ese texto en el
    montaje, el dispositivo o el tipo.
  - **Solo discos** (marcado de fábrica) oculta tmpfs, overlay, squashfs,
    los de solo lectura y demás sistemas que no se llenan con el uso.
  - Los discos que vigila la barra llevan una marca de color y se ven
    siempre. Si hay varios en la barra, al pulsar otro el panel pasa a
    apuntar a ese.
- **Procesos**: los 15 que más CPU usan (**Más CPU**) o los 15 que más
  memoria ocupan (**Más memoria**), con PID, usuario, % de CPU, % de
  memoria, memoria y orden; debajo, el total de procesos.
- **CPU** y **Carga**: uso total, procesador, núcleos y carga media a 1, 5 y
  15 minutos (también por núcleo); gráficas de los últimos 10 minutos (uso y
  carga a 1 minuto) y el uso de cada núcleo.
- **Memoria** e **Intercambio (swap)**: una barra con lo que está en uso, la
  caché que se puede liberar y lo libre; disponible, búferes y caché, total
  e intercambio; y una gráfica de los últimos 10 minutos.
- **Red**: bajada, subida, recibido y enviado de cada interfaz y una gráfica
  del tráfico. Con **Todas las interfaces** salen también la de bucle local
  y las virtuales, que no cuentan en el total.
- **Usuarios**: quién está conectado según `who` (usuario, terminal, desde
  cuándo y desde dónde).
- **Nombre, destino, IP, sistema, kernel, tiempo encendido y hora**: la ficha
  completa del equipo: sesión, conexión, nombre, sistema operativo, kernel y
  arquitectura, versión del kernel, procesador y núcleos, memoria, tiempo
  encendido y cuándo arrancó (en la hora de este equipo), hora del servidor y
  las direcciones IP de cada interfaz.

**📋 Copiar** copia el detalle como texto separado por tabuladores; los
valores de la ficha del sistema también se pueden seleccionar.

Las gráficas usan las muestras que ya toma la barra. Lo que la barra no
pregunta (todos los discos, procesos, usuarios, uso por núcleo, direcciones,
modelo del procesador) se pide por otro canal de la misma conexión, y solo
mientras su panel está abierto:

- las órdenes tienen la salida acotada (`ps … | sort | head`, `who | head`,
  `df -Pk`, `ip -o addr` o `ifconfig`) y no usan `sudo`;
- en el servidor llevan la marca `detalle=<panel>`, para reconocerlas en
  `ps`;
- al cerrar el panel dejan de ejecutarse.

### Panel de estado de una carpeta

Clic derecho sobre una carpeta (o una vista guardada) → **📊 Panel de
estado** (o, en la paleta,
«Panel de estado de los equipos de una carpeta», que toma la carpeta
seleccionada). Se abre una ventana que vigila a la vez todos los equipos SSH
de la carpeta y de sus subcarpetas:

- **Qué muestra de cada equipo**: estado de la conexión, latencia, uso de
  CPU, carga, memoria, el disco más lleno, tiempo encendido, una minigráfica
  de los últimos minutos (CPU o carga) y la hora del último dato. Con el
  ratón sobre una fila se ve el detalle: carga a 1, 5 y 15 minutos, memoria,
  todos los discos y el error si lo hay. Lo que un equipo no da (otro Unix,
  un BusyBox recortado) queda vacío.
- **Refresco**: cada 10 segundos de fábrica. Cada equipo conserva su
  conexión entre refrescos; por ella corre una consulta ligera (lee `/proc`
  y llama a `df`) y se mide la latencia con un sondeo SSH. Al cerrar la
  ventana se cierran todas las conexiones. Plegada (el triángulo del título)
  sigue vigilando y avisando, pero no repinta.
- **Tabla**: pulsar el título de una columna ordena por ella, y otra vez, al
  revés. La caja busca como el árbol (nombre, dirección, usuario, carpeta,
  notas o `#etiqueta`) y también por el estado, por una comprobación que falla
  o por una alerta escrita entera. «Solo con problemas» deja lo que va mal.
  Doble clic abre el terminal del equipo; botón derecho → «Reintentar ahora».
- **Conexiones**: como mucho 32 abiertas a la vez (ajustable), y se abren de
  cuatro en cuatro. Si la carpeta tiene más equipos que el tope, se turnan:
  cada uno conecta, da sus datos y cede el sitio.
- **Si un equipo cae** se reintenta solo, con esperas de 2, 5, 10, 20, 30,
  60 y 120 segundos. No se insiste si lo que falla es la autenticación o la
  clave del servidor; si ha cambiado, el panel lo dice y hay que conectarse a
  ese equipo a mano para revisarla.
- **Credenciales**: las contraseñas o passphrases que no estén en el baúl, y
  las claves de servidores desconocidos, se preguntan como en el resto de la
  aplicación al abrir el panel o al pulsar «Reintentar ahora». Si se
  cancela, el equipo queda en «falta credencial» y los demás siguen. Las
  reconexiones automáticas nunca preguntan. Al bloquearse el baúl el panel
  olvida las credenciales; al desbloquearlo, los equipos que esperaban una
  se reintentan solos.
- **Alertas** (botón «⚙ Refresco y alertas»):
  - CPU por encima del 90 %, o carga por encima de 2 por núcleo, durante 3
    muestras seguidas;
  - memoria por encima del 90 %;
  - disco más lleno por encima del 90 %;
  - equipo inalcanzable (falla el intento de conectar) o sin acceso (falta
    una credencial, o el servidor la rechaza).

  La fila se resalta y el dato va en rojo. La aplicación avisa en su barra
  de estado, al pie de la ventana, al saltar una alerta y al resolverse, no en
  cada muestra; las que coinciden van en un solo aviso. Al saltar avisa
  también el escritorio (véase «Avisos del sistema operativo»). Abajo queda el
  historial de las últimas 200. Cada umbral se puede cambiar o desactivar; se
  guardan en `settings.json` (`panel_estado`).

### Comprobaciones programadas del panel de estado

El botón **☑ Comprobaciones** del panel abre la ventana de **Comprobaciones
programadas**: órdenes propias que el panel ejecuta cada cierto tiempo en los
equipos de una carpeta y de sus subcarpetas, o en todos.

- **Qué tiene cada una**: nombre, carpeta, orden, **Cada** (mínimo 30 s; de
  fábrica 5 min), **Tiempo máximo**, **Se da por buena si** y **Avisar tras**
  N **fallos seguidos** (2 de fábrica).
- **Cuándo se da por buena**: el código de salida es 0; la salida contiene o
  no contiene un texto (literal, distingue mayúsculas); o el primer número
  suelto de la salida es menor o mayor que un valor.
- **Crear y guardar**: **➕ Nueva** o **Ejemplos** (servicio de systemd
  activo, puerto local a la escucha, espacio ocupado en un directorio). Nada
  se ejecuta hasta pulsar **Guardar**; también hay **Descartar** y
  **🗑 Eliminar**.
- **Cómo se ejecutan**: por la conexión que el panel ya tiene con cada
  equipo, una a una, respetando el tope de conexiones. La salida se acota y
  se enseña como texto.
- **En la tabla**, cada comprobación es una columna con ✔, ✖ (ámbar si es un
  fallo suelto, rojo si ya avisó) o ? (no se sabe; por ejemplo, equipo
  caído). Al pasar el ratón se ven el estado, desde cuándo, la última
  ejecución y su salida. Clic derecho en una fila → **☑ Repetir sus
  comprobaciones ahora**.
- **Resumen y avisos**: el resumen cuenta «N comprobaciones en fallo». Al
  pasar de bien a mal (tras N fallos seguidos) y al recuperarse, entra en el
  historial de alertas y avisa como las de umbral, sin repetirse mientras
  siga mal. Tras un fallo se repite antes (al minuto, como mucho) para
  confirmarlo.
- **Segundo plano**: **Seguir vigilando con la ventana cerrada** (en esta
  ventana y en **⚙ Refresco y alertas**) mantiene el panel trabajando al
  cerrar su ventana. En la barra de estado queda un indicador («📊 2
  comprobaciones en fallo», «📊 Vigilando N equipo(s)»): un clic vuelve a
  abrir el panel y el botón derecho ofrece **📊 Abrir el panel** y
  **⏹ Dejar de vigilar**. **Con GodRemote cerrado no se vigila nada.**
- **Dónde se guardan**: en `settings.json` (`panel_estado.comprobaciones` y
  `segundo_plano`). Se sincronizan entre tus equipos con ese ajuste; si
  llegan cambios con un panel abierto, se avisa y se aplican al recargar
  (🔄). Nunca se publican ni se aceptan por las carpetas compartidas.

### Temas

De fábrica GodRemote **sigue al sistema operativo**: usa el tema «GodRemote
Claro» si el sistema está en modo claro y «GodRemote Oscuro» si está en modo
oscuro, y cambia solo cuando cambia el sistema (a los pocos segundos; hasta
unos veinte si la ventana está en reposo). **🎨 Temas** abre el gestor:

- **Seguir al sistema (claro u oscuro)** activa o desactiva ese modo. Con él
  activado se elige qué tema va con cada modo —cualquiera de la lista, también
  los tuyos— y se ve en cuál está el sistema.
- Elige un tema de la lista y se aplica al instante. Siguiendo al sistema,
  queda como el tema del modo en que está en ese momento; sin seguirlo, es el
  tema fijo.
- **Duplicar y editar** abre el editor, con todo agrupado por secciones. Los
  cambios se ven en vivo:
  - **Colores** de la interfaz y del terminal, incluidos los 16 ANSI.
  - **Letra e interlineado**: tamaño de la letra de la interfaz, títulos,
    texto pequeño, botones, terminal y barra de información; interlineado de
    la interfaz y del terminal, y separación entre las letras del terminal.
  - **Separaciones y forma**: separación horizontal y vertical entre
    elementos, relleno de los botones, alto mínimo de filas y botones,
    redondeo, grosor de bordes, márgenes de ventanas y menús, sangría del
    árbol, ancho de las barras de desplazamiento y margen del terminal.
  - **Fondo del terminal** (véase más abajo).
- **Descargar tema base** guarda un JSON legible para modificarlo con
  cualquier editor de texto; **Importar un tema** lo carga (también se puede
  soltar el fichero sobre la ventana).

El modo del sistema se lee del registro en Windows («modo de aplicación» de
*Personalización → Colores*), de las preferencias en macOS y, en Linux, del
portal de escritorio (`org.freedesktop.appearance`), o en su defecto de la
configuración de GNOME/GTK o de KDE. Si no se puede averiguar —un gestor de
ventanas sin escritorio, por ejemplo— se usa el tema fijo. Quien ya había
elegido un tema en una versión anterior lo conserva: el modo automático solo
se activa solo si seguía con el de fábrica.

**«GodRemote Claro»** está hecho para leerse bien (con el contraste medido
según WCAG):

- sin blanco puro en las superficies grandes; las ventanas, los menús y las
  barras son un punto más claros que los paneles;
- los botones, los campos y las casillas llevan borde (también en los temas
  claros propios, calculado a partir de sus colores);
- la selección es azul claro con el texto en azul oscuro, y ese mismo azul
  marca el campo que tiene el foco;
- los colores del terminal están pensados para fondo claro: los 16 colores
  ANSI llegan al menos a 4,5:1 sobre su fondo, y el texto tenue de la
  interfaz, a 5,4:1.

Un tema es un JSON como este; los campos que falten se toman del tema base
(el fichero que da «Descargar tema base» los trae todos):

```json
{
  "nombre": "Mi tema",
  "oscuro": true,
  "interfaz": { "fondo": "#1b1b1b", "acento": "#d35400", "texto": "#c4c4c4" },
  "terminal": { "fondo": "#1a120b", "texto": "#ffd9a8", "ansi": { "rojo": "#cc6666" } },
  "letra": { "interfaz": 14, "terminal": 16, "interlineado_terminal": 1.2 },
  "forma": { "redondeo": 4, "espaciado": 8, "relleno_botones_vertical": 4 },
  "fondo_terminal": { "tipo": "texto", "texto": "PRODUCCIÓN", "color": "#ff5c5c",
                      "opacidad": 15, "giro": -25, "repetir": true }
}
```

### Fondo del terminal

En el editor de temas, **Fondo del terminal** permite poner detrás del texto:

- un **texto** (por ejemplo `PRODUCCIÓN`), con su tamaño, color y giro, una
  sola vez o repetido por todo el terminal como una marca de agua;
- un **dibujo ASCII**, escrito, pegado o cargado de un fichero de texto;
- una **imagen** (PNG, JPEG, GIF, BMP o WebP), a su tamaño, ajustada,
  rellenando, estirada o en mosaico.

En los tres casos se elige la **opacidad** (de 0 a 100 %) y la posición. La
imagen se guarda dentro del propio tema, así que al exportarlo viaja con él;
las muy grandes se reducen al cargarlas.

Cada equipo puede tener además **su propio fondo**, que sustituye al del
tema: en la ficha de la sesión, «Terminal: color de la pestaña, barra y
fondo» → «Fondo propio para este equipo». Sirve para distinguir de un vistazo los
servidores delicados.

### Otra consola en el mismo equipo

**🗗 Otra consola aquí** (`Ctrl+Mayús+N`) abre otra pestaña en el mismo equipo
**por la conexión que ya tienes**: sin contraseña, sin código y sin volver a
pasar por los saltos. Está en el menú del botón derecho del terminal y en el
de su pestaña, en la paleta de órdenes y, si se quiere, en la barra de arriba
(**⚙ Ajustes → Menú**).

- Empieza **en la misma carpeta** si la shell la anuncia: en el título de la
  ventana (lo hace el `bash` de Debian, Ubuntu o Fedora tal como viene) o con
  la secuencia OSC 7. Si no, en la de inicio.
- Sale **al lado** de la primera y con el teclado. En un mosaico de terminales
  elegidos se suma a él; si la primera va en una ventana propia, sale en la
  principal.
- **Cerrar una no corta las otras**, tampoco si se cierra la primera. Si se
  corta la conexión caen todas, y cada una vuelve por su cuenta.
- **Los túneles del equipo no se abren dos veces**: siguen mientras quede
  alguna consola. Las aplicaciones gráficas (X11) y el agente SSH reenviado
  valen en todas.
- Las **órdenes al conectar** no se envían en la nueva, que podrían sacarla de
  su carpeta; sí cuando esa pestaña se reconecta.
- Desde una pestaña con **tmux** abre una shell normal en la carpeta del panel
  que se ve, sin preguntar por la sesión. Desde la shell de un **contenedor**,
  otra en el mismo contenedor. Desde una pestaña como **root**, la nueva entra
  con el usuario de siempre.
- Si el servidor no admite más sesiones en la misma conexión (`MaxSessions`),
  se conecta de nuevo y la pestaña lo dice.

**Duplicar** sigue abriendo una conexión aparte.

### Vista dividida

**⊞ Dividir**, a la izquierda de las pestañas, reparte los terminales en
mosaico: todos los abiertos o solo los que elijas, con las columnas que
quieras. Un clic en un terminal le da el teclado (se marca con un marco);
doble clic en su título, o su botón de ampliar, lo deja a pantalla completa.
Su **×** cierra la pestaña, con la pregunta de siempre si la sesión está
conectada.
Con la vista dividida activa, el botón **📡 Difusión** pasa a la barra de
pestañas: es la forma cómoda de escribir en varios servidores viendo lo que
responde cada uno. **🔌 Conectar con todos** puede abrir así, de una vez, los
equipos de una carpeta.

### Espacios de trabajo

**📑 Espacios**, en la barra superior, guarda y abre conjuntos de pestañas
con nombre. Por ejemplo, «Guardia»: cuatro terminales a producción en
mosaico, el panel de estado de una carpeta y un túnel del gestor.

- **💾 Guardar lo abierto como espacio…** guarda:
  - las pestañas en su orden, con el nombre que se les puso a mano, su sesión
    de tmux y, en los exploradores, sus carpetas;
  - cuál está activa;
  - la vista dividida: qué terminales y cuántas columnas;
  - si se marcan sus casillas, los **túneles del gestor en marcha** y el
    **panel de estado abierto**.

  Se guarda **como espacio nuevo** o **encima de uno que ya existe**. El
  diálogo enseña lo que se guardará y lo que no se puede reabrir, con el
  porqué: contenedores, conexiones rápidas, temporales o de un enlace, editor
  de ficheros remotos, comparaciones de ficheros y servidor X.
- **Abrir**: desde el menú (**▶ Guardia**), desde la paleta («Espacio de
  trabajo: Guardia») o desde la línea de órdenes con
  `godremote --espacio "Guardia"` (también `--workspace`; por su nombre, sin
  distinguir mayúsculas, o por su identificador). Si GodRemote ya está
  abierto, lo abre esa ventana.
- Con pestañas abiertas se pregunta **Añadir a lo abierto** o **Cerrar lo
  abierto y abrir**:
  - el cierre pasa por las preguntas de siempre (sesiones conectadas,
    ficheros sin guardar); si se cancela, no se abre nada;
  - los túneles del espacio que no estén en marcha se inician;
  - abrir un espacio no cuenta en «🕘 Recientes».
- **Gestionar los espacios de trabajo…** ofrece **▶ Abrir**, **⟳ Actualizar
  con lo abierto ahora** (el diálogo de guardar, encima de ese), **✏
  Renombrar**, **⬆** / **⬇** para ordenar, **🗑 Borrar** (pregunta antes y no
  cierra nada) y **Abrir este espacio al arrancar**: mientras esté marcado,
  sustituye a reabrir las pestañas de la última vez. Con el ratón sobre el
  nombre se ven sus pestañas.
- **Lo que ya no existe** (equipos, carpetas o vistas del panel, túneles) se
  salta al abrir y se avisa en la barra de estado. El último aviso queda en
  la ventana de gestión, que además avisa de antemano de las pestañas cuyo
  equipo ya no existe.
- Se guardan en `espacios.json`, entran en la copia de seguridad y se
  sincronizan entre tus equipos, con su orden. No se publican en las carpetas
  compartidas.

### Buscar, registrar y reconectar

- **Buscar** (`Ctrl+Mayús+F` o el botón 🔍): busca en la pantalla y en todo
  el historial, resalta las coincidencias y salta entre ellas con Intro y
  Mayús+Intro.
- **⏺ Registrar** guarda en un fichero de texto lo que vaya mostrando el
  terminal, sin colores ni secuencias de escape. En **⚙ Ajustes → Ficheros y
  registros** se puede
  pedir que se registre siempre, con la hora en cada línea, y elegir la
  carpeta. Para guardar la sesión con sus tiempos y volver a verla, véase
  «Grabar y reproducir sesiones».
- **Reconexión**: si un terminal o un explorador SFTP pierde la conexión, se
  vuelve a conectar solo, con esperas crecientes, conservando lo que había en
  pantalla (véase «SFTP: si se corta la conexión»). No se reintenta si lo que
  falla es la contraseña o la clave, si el servidor ha cambiado de clave (pulsa
  **Reconectar** para comparar las huellas), si uno de sus saltos ya no está en
  el árbol, ni si cierras tú la sesión. Un servidor que acepta la conexión y no
  contesta al saludo SSH en 30 s se da por caído, en vez de quedarse en
  «Conectando…». Con GodRemote minimizado, las conexiones y los túneles caídos
  se reintentan igual. Se ajusta (o se desactiva) en **⚙ Ajustes →
  Conexiones**; en **General** se puede pedir que al arrancar se reabran las
  pestañas de la última vez.

### Mantener viva la conexión (keepalive)

En **⚙ Ajustes → Conexiones → Conexión**, la fila **Mantener viva la conexión: cada [N]
s; darla por perdida tras [M] sin respuesta**. De fábrica, cada 30 s y
perdida tras 4: unos 150 s sin recibir nada.

- SSH (también SFTP, saltos, túneles y panel de estado) usa el keepalive del
  protocolo. Cualquier cosa que llegue del servidor pone la cuenta a cero.
  Si no contesta a M seguidos, la conexión se da por perdida en unos
  N×(M+1) s y la reconexión automática la vuelve a abrir.
- Telnet, VNC, RDP integrado y FTP usan el keepalive de TCP del sistema, con
  el mismo intervalo y M pruebas.
- **0 s**: no se manda. **0 sin respuesta**: se manda, para que cortafuegos
  y routers no olviden la conexión, pero nunca se da por perdida. Es para
  servidores que no contestan a los keepalives.
- Cada equipo puede tener el suyo: en su ficha, **Conexión: keepalive →
  Keepalive propio para este equipo**. Una carpeta puede dárselo a sus
  equipos: **✏ Editar carpeta… → Valores para los equipos de esta carpeta →
  Keepalive para estos equipos**.

**Sesiones que se cierran solas.** Si una sesión acaba con «La shell del
servidor ha cerrado la sesión por llevar un rato sin teclear nada (TMOUT o
autologout del servidor)…», es el servidor quien la cierra (en los
endurecidos suele ser `TMOUT=900`, 15 minutos) y ningún keepalive lo evita;
con tmux se vuelve a la misma sesión al reconectar. Bloquear el baúl tampoco
cierra sesiones (véase «Baúl de credenciales»).

### Switches y routers antiguos

Muchos switches, routers y servidores viejos solo hablan algoritmos SSH que ya
no se consideran seguros. De fábrica GodRemote no los usa: la conexión se para
antes de enviar nada y el mensaje dice qué ofrece el servidor y si permitirlos
lo arregla. Arriba de la pestaña, **Permitirlos en este equipo y reconectar**
los permite y vuelve a conectar; se apuntan en su ficha cuando se ha conectado
con él y han hecho falta (si se rechaza su clave, la ficha no cambia). Si con
quien no se entiende es con un salto, dice cuál y los permite en él.

También se marcan a mano:

- en la ficha del equipo, **Permitir algoritmos SSH antiguos**;
- en una carpeta, **✏ Editar carpeta… → Valores para los equipos de esta
  carpeta → Permitir algoritmos SSH antiguos con estos equipos**. Un equipo o
  una subcarpeta pueden decir que no a lo que permite la de arriba.

**Qué supone**: alguien con medios que esté en la red podría descifrar la
conexión o hacerse pasar por el equipo. Permítelos solo donde no haya otra
cosa.

**Qué se añade**, detrás de lo de siempre (quien admita algo mejor lo sigue
usando):

- intercambio de claves: `diffie-hellman-group14-sha1`,
  `diffie-hellman-group-exchange-sha1` (de 2048 bits o más) y
  `diffie-hellman-group1-sha1`; y, delante de ellos, `ecdh-sha2-nistp256`,
  `ecdh-sha2-nistp384` y `ecdh-sha2-nistp521`, que no son inseguros pero la
  librería SSH no ofrece de fábrica;
- cifrado: `aes256-cbc`, `aes192-cbc`, `aes128-cbc` y `3des-cbc`;
- integridad: `hmac-sha1` y `hmac-sha1-etm@openssh.com`.

La clave de servidor `ssh-rsa` y la firma con SHA-1 de una clave RSA de
usuario, cuando el servidor no admite nada mejor, valen siempre, sin marcar
nada.

Vale para todo lo que va por SSH: terminales, SFTP, túneles, saltos, el panel
de estado, las órdenes en varios equipos, seguir un fichero y el diagnóstico.
Cada equipo lleva su permiso: el de un salto no vale para el destino, ni al
revés. Se mira al conectar: con una pestaña ya abierta basta con reconectar.

Mientras se use alguno, la cabecera de la pestaña lleva **🔓 SSH antiguo**
(solo el candado si falta sitio); al pasar el ratón dice con qué se ha
conectado y a qué equipo.

En una conexión rápida o temporal, en un equipo de una carpeta compartida y en
los que genera un inventario, el botón es **Permitirlos solo en esta pestaña y
reconectar**: no hay ficha que cambiar. Vale también para lo que se abra desde
esa pestaña. El permiso no se publica en las carpetas compartidas ni se acepta
de ellas, ni llega al importar equipos; sí se sincroniza entre tus equipos.

La edición «SSH reforzada» no los lleva: no enseña la casilla, conserva el
permiso que tenga cada equipo y, si la conexión falla por eso, lo dice.

### tmux: volver a la misma sesión tras un corte

Cuando se corta la red, la sesión SSH muere y con ella lo que estuviera en
marcha. Si el servidor tiene tmux, GodRemote puede volver a la misma sesión,
con todo lo que tuviera en marcha.

- En la ficha de un equipo SSH, en «Terminal: color de la pestaña, barra y
  fondo», la fila **tmux** ofrece **No** (de fábrica), **Preguntar al
  conectar** o **Siempre esta sesión:** con su nombre (si no existe, se
  crea). Una carpeta puede dar este valor a sus equipos (**✏ Editar
  carpeta…** → **tmux en sus equipos SSH**); si el equipo lo hereda, su
  ficha lo indica: «Como su carpeta “…”: …».
- **Al conectar**, antes de abrir la shell, GodRemote pregunta al servidor qué
  sesiones de tmux tiene, por un canal aparte de la misma conexión.
  - Con **Preguntar** aparece un selector dentro de la pestaña: cada sesión
    con su nombre, sus ventanas, si está **libre** o **en uso** y cuándo se
    creó, y debajo **➕ Nueva sesión:** con un nombre propuesto (**Crear y
    entrar**) y **Sin tmux: la shell normal**. Se maneja con las flechas e
    Intro; Esc sigue sin tmux.
  - Con **Siempre** se entra directamente.
  - Si el servidor no tiene tmux, se abre la shell normal y se avisa una
    sola vez en la pestaña.
- **Al reconectar** (sola o con **⟳ Reconectar**) y **al reabrir las
  pestañas al arrancar** se vuelve a la misma sesión sin preguntar. Si en
  esa pestaña se eligió **Sin tmux**, se vuelve a la shell normal.
- **En la cabecera** del terminal aparece **tmux: nombre**, con un menú:
  **Soltar la sesión** cierra la pestaña sin preguntar y deja la sesión viva
  en el servidor; **Cambiar de sesión…** abre el mismo selector para pasar la
  pestaña a otra sesión o a una nueva, sin volver a conectar.
- **Órdenes al conectar**: con tmux solo se envían cuando la sesión se acaba
  de crear, nunca al volver a una que ya existía (se teclearían dentro de lo
  que estuviera en marcha). Quien decide si la sesión es nueva es el propio
  tmux, así que el resultado es correcto aunque dos pestañas lleguen a la
  vez.
- **Duplicar** una pestaña con tmux pregunta en qué sesión entrar. La de la
  pestaña original sale **en uso** y se puede elegir: tmux deja que dos
  terminales la compartan. La vista dividida y la difusión funcionan igual.
- **🗗 Otra consola aquí** no pregunta: abre una shell normal, sin tmux, en la
  carpeta del panel que se ve, y al reconectar sigue sin tmux.

### Contenedores: Docker, Podman y Kubernetes

La ventana de contenedores se abre de tres formas:

- Clic derecho sobre un equipo SSH → **🐳 Contenedores…** (abre una conexión
  propia).
- **🛠 Herramientas → 🐳 Contenedores…** en un terminal SSH: para su equipo,
  aprovechando la misma conexión.
- La flecha de **💻 Terminal local** → **🐳 Contenedores de este equipo…**

Enseña lo que corre en ese equipo, con las herramientas que tenga:

- **Docker y Podman**: nombre, imagen, estado, puertos y antigüedad de cada
  contenedor. **Ver también los parados** añade los detenidos. Los puertos TCP
  que publica un contenedor en marcha (`0.0.0.0:8080->80/tcp`) se pueden
  pulsar: se abren en el navegador que sale por ese equipo, o en el tuyo si
  son los contenedores de esta máquina.
- **Kubernetes**, si hay `kubectl`: el contexto actual a la vista y un
  selector de **Espacio de nombres** (el del contexto, «(todos)» o uno
  concreto). Cada pod sale con su estado, cuántos contenedores están listos,
  sus reinicios y su antigüedad, y debajo sus contenedores.
- Lo que no está instalado no aparece; si no hay nada, se dice. La caja
  «filtrar…» busca en nombres, imágenes, estados, puertos y espacios de
  nombres, y **⟳ Actualizar** vuelve a preguntar.

En cada contenedor:

- **💻** abre una shell dentro, en una pestaña (con `bash` si lo tiene; si
  no, `sh`). Se titula «contenedor @ equipo», lleva el color, el fondo y las
  protecciones de su equipo y es un terminal normal: búsqueda, registro,
  difusión y vista dividida. **⟳ Reconectar** vuelve a entrar, y **Duplicar**
  y **🗗 Otra consola aquí** abren otra shell en el mismo contenedor; la
  segunda, siempre por la conexión que ya hay (en los contenedores de otro
  equipo).
- **📄** abre su registro en una pestaña: las últimas 200 líneas y lo que
  vaya llegando. `Ctrl+C` o cerrar la pestaña lo corta.
- **▶ ⏹ ⟳** arrancan, paran y reinician (Docker y Podman), con
  confirmación.

**Usar sudo para docker/podman** (en la ventana y en la ficha del equipo,
«Avanzado») sirve para servidores donde el usuario no está en el grupo
`docker`. Se usa `sudo -n`: si sudo pide contraseña, la ventana lo dice y no
se queda esperando (hay que permitirlo sin contraseña o añadir el usuario al
grupo). `kubectl` va siempre sin sudo.

### Enlaces, palabras resaltadas y avisos de actividad

- **Enlaces**: las direcciones `http://`, `https://`, `ftp://` y `www.…` que
  aparezcan en el terminal se subrayan al pasar el ratón y se abren en el
  navegador con **un clic**, o con el botón derecho (**🔗 Abrir enlace** /
  **Copiar enlace**). Un enlace partido en dos filas se reconoce entero. Los
  que marca el propio servidor con un texto propio, en «Enlaces con texto
  propio (OSC 8)».
  - El doble y el triple clic siguen eligiendo la palabra y la línea, y
    arrastrar selecciona, también desde un enlace. Si hay algo seleccionado,
    el clic solo quita la selección.
  - Si prefieres **Ctrl+clic** (`Cmd` en macOS), desmarca **⚙ Ajustes →
    Resaltado y enlaces → Abrir los enlaces con un clic**. Ctrl+clic abre
    siempre, esté como esté la casilla.
  - Si el programa del servidor usa el ratón (htop, mc…), el clic es suyo:
    **Mayús+clic** abre el enlace.
  - Si el texto aparenta otra dirección, o la dirección lleva un usuario
    delante del equipo (`https://banco.example@otro.example`), se pregunta
    antes de abrirla y se enseña adónde va de verdad.
- **`localhost` es el del servidor**: lo que un servidor escribe como
  `http://localhost:3000` es suyo, no de tu ordenador. En un terminal SSH
  conectado, `localhost`, `*.localhost`, `127.x.x.x`, `[::1]` y `0.0.0.0` se
  abren en el [navegador que sale por ese
  equipo](#navegador-tunelizado-por-el-servidor).
  - Al pasar el ratón se dice por qué equipo saldrá. Si desde él has saltado
    con `ssh` a otra máquina, el `localhost` que escriba esa otra se busca en
    el equipo de la pestaña. Lo mismo con el de un contenedor, en su shell o
    en su registro: se llega si publica ese mismo puerto.
  - Si ya tienes abierto un túnel local hacia ese puerto, se usa ese, con tu
    navegador de siempre.
  - Con cualquier otra dirección, **🌐 Abrir por este servidor**, en el menú
    del botón derecho, la abre por él.
  - Sin un navegador compatible, se abre con el del sistema y se avisa.
  - En los terminales locales, por el puerto serie o por Telnet, y en las
    grabaciones, siempre se usa el navegador del sistema.
- **Palabras resaltadas**: `error`, `failed`, `denied`… salen en rojo;
  `warning`, `timeout`… en amarillo; `ok`, `success`, `done`… en verde. En **⚙
  Ajustes → Resaltado y enlaces** se cambian esas reglas, se añaden otras
  (véase «Reglas de resaltado») o se apaga todo. Lo que el servidor ya haya
  coloreado se deja como está, y dentro de una dirección web no se pinta nada.
- **Actividad**: una pestaña de terminal que recibe salida mientras miras
  otra se destaca; si además ha sonado la campana, lleva un 🔔. Se destacan
  también la de un fichero que se sigue, cuando le llegan líneas, y la de un
  explorador con un fichero editado fuera que no se sube porque ha cambiado en
  el servidor. Se quita al abrirla, y se puede desactivar en **⚙ Ajustes →
  Apariencia → Pestañas**.

### Reglas de resaltado

En **⚙ Ajustes → Resaltado y enlaces** hay una lista de reglas: cada una busca
algo y lo pinta de un color, en los terminales y en **📜 Seguir**. **➕ Añadir
regla** ofrece cuatro clases:

| Regla | Qué pinta |
|-------|-----------|
| **Palabras** | Palabras o frases separadas por comas, solo si están enteras |
| **Direcciones IP** | IPv4 e IPv6, o solo una de las dos, con su `/24` o su `%eth0` si los llevan |
| **Direcciones MAC** | `00:1a:2b:3c:4d:5e`, `00-1A-2B-3C-4D-5E` y `001a.2b3c.4d5e`, y como las escribe macOS, sin el cero de delante (`0:1c:42:0:0:8`) |
| **Expresión regular** | Lo que coincida con ella. **Plantillas** inserta una para direcciones IPv4, direcciones MAC, identificadores UUID o fecha y hora, y se retoca |

Ninguna distingue mayúsculas. Una hora, la huella de una clave, un UUID o un
`std::vec` no se confunden con una dirección.

**El color.** Una regla nueva nace con un color que no use ninguna otra. Al
pulsar el botón del color se abre un panel con los seis del tema (cambian con
él), ocho fijos, un selector para cualquier otro y un campo para el código
(`#3fa7d6`). Si el elegido apenas se distingue del fondo del terminal, sale un
⚠ a su lado, pero se respeta.

**El orden.** Si dos reglas chocan, gana la que va antes: con ⬆ y ⬇ se suben y
se bajan. **Restablecer** vuelve a las tres de fábrica, y pregunta antes de
borrar las tuyas. Caben 32.

**Probar con.** Debajo de la lista hay una línea de ejemplo, pintada como
saldría en un terminal: escribe o pega encima lo que quieras probar.

**Las expresiones regulares:**

- No distinguen mayúsculas; `(?-i)` al principio lo cambia.
- No admiten `(?=…)`, `(?!…)`, `(?<=…)` ni `(?<!…)`, referencias como `\1` ni
  clases como `\p{L}`.
- Una mal escrita se guarda, pero no pinta, y debajo dice en rojo por qué. Las
  demás reglas siguen funcionando.
- Tienen topes para que una mala no frene la ventana: 500 caracteres, los 2000
  primeros de cada línea y unos milisegundos cada vez que cambia la pantalla.
  La que los agota una y otra vez se apaga hasta que la cambies, pulses
  **Volver a probar** o reinicies GodRemote.

Las reglas se sincronizan con los demás ajustes. Un equipo con la 0.15 no
pinta las direcciones ni las expresiones (las enseña como texto, con un
marcador como `{{ip}}`), pero no las pierde.

### Portapapeles desde el servidor (OSC 52)

Los programas del servidor (vim, tmux, neovim, `osc52`…) pueden copiar texto
al portapapeles de este equipo, y la barra de estado avisa: «El servidor ha
copiado N caracteres al portapapeles». El servidor nunca puede leerlo: las
peticiones de lectura no se contestan. Vale en los terminales SSH, Telnet,
locales y de puerto serie.

En **⚙ Ajustes → Terminal → Terminal: portapapeles del servidor y órdenes →
Portapapeles desde el servidor (OSC 52)** se elige:

- **Permitir** (de fábrica).
- **Preguntar**: sobre el terminal aparece «📋 El servidor quiere copiar N
  caracteres al portapapeles», con la primera línea y los botones
  **Permitir** y **No permitir**. No bloquea el teclado.
- **No permitir**: se avisa una sola vez por pestaña.

Dentro de tmux hace falta `set -g set-clipboard on` en el `~/.tmux.conf` del
servidor: con lo de fábrica (`external`), tmux no lo reenvía.

### Enlaces con texto propio (OSC 8)

- El texto que el servidor marca como enlace se ve subrayado, más tenue que
  el enlace bajo el puntero.
- Se abre con **un clic** o con **🔗 Abrir enlace** / **Copiar enlace** del
  botón derecho, como los demás enlaces. Solo `http`, `https` y `ftp`; el
  resto (los `file://` de `ls --hyperlink`, `javascript:`, `ssh://`…) se queda
  como texto normal.
- Al pasar el ratón se ve la dirección **real**. Si el texto parece otra
  dirección, se avisa: «⚠ El texto dice «banco.example», pero el enlace lleva
  a otro sitio». Y al pulsarlo se pregunta antes de abrirlo.
- Los enlaces siguen al texto al desplazarse, al redimensionar y en el
  historial.
- Si se desmarca **⚙ Ajustes → Resaltado y enlaces →
  Reconocer las direcciones web**, tampoco hay enlaces OSC 8.
- Dentro de tmux (3.4 o posterior) hace falta
  `set -as terminal-features ',xterm-256color:hyperlinks'` en el
  `~/.tmux.conf` del servidor.

### Navegar por las órdenes (OSC 133)

Si la shell marca sus órdenes:

- **Ctrl+Mayús+⬆** y **Ctrl+Mayús+⬇** saltan al indicador anterior o al
  siguiente, que queda arriba del todo. También están en el menú del botón
  derecho (**⬆ Ir al indicador anterior**, **⬇ Ir al indicador siguiente**)
  y en la paleta.
- **Copiar la salida de la última orden** (menú del botón derecho y paleta),
  y **Copiar la salida de esta orden** al pulsar con el botón derecho sobre
  una orden.
- Una marca en el margen izquierdo de cada indicador dice cómo terminó su
  orden: verde con código 0, roja con otro. Al pasar el ratón: «La orden
  terminó con error (código 2)». Se quita en **⚙ Ajustes → Terminal → Terminal:
  portapapeles del servidor y órdenes → Marcar en el margen cómo terminó
  cada orden**.
- Sin marcas, esas entradas del menú salen desactivadas con una ayuda, y el
  atajo explica en la barra de estado cómo activarlas.

fish 4 y PowerShell marcan sus órdenes solos. Para bash y zsh, añade al
**final** del fichero de arranque del equipo donde corre la shell (el
servidor o, para un terminal local, este equipo) el fragmento que le toque.
Los dos se pueden leer varias veces sin duplicar nada y no cambian `$?`.

Para bash (`~/.bashrc`, bash 4.4 o posterior):

```bash
# GodRemote: la shell marca sus órdenes (OSC 133). Al final de ~/.bashrc.
if [[ $- == *i* ]]; then
  __godremote_osc133() {
    local s=$?
    printf '\e]133;D;%s\a' "$s"
    return $s
  }
  [[ $PROMPT_COMMAND == *__godremote_osc133* ]] ||
    PROMPT_COMMAND="__godremote_osc133${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
  [[ $PS0 == *'133;C'* ]] || PS0='\e]133;C\a'"$PS0"
  [[ $PS1 == *'133;A'* ]] || PS1='\[\e]133;A\a\]'"$PS1"'\[\e]133;B\a\]'
fi
```

Para zsh (`~/.zshrc`):

```zsh
# GodRemote: la shell marca sus órdenes (OSC 133). Al final de ~/.zshrc.
if [[ -o interactive ]]; then
  __godremote_osc133_precmd() { print -n "\e]133;D;$?\a" }
  __godremote_osc133_preexec() { print -n "\e]133;C\a" }
  (( ${precmd_functions[(I)__godremote_osc133_precmd]} )) ||
    precmd_functions=(__godremote_osc133_precmd $precmd_functions)
  (( ${preexec_functions[(I)__godremote_osc133_preexec]} )) ||
    preexec_functions+=(__godremote_osc133_preexec)
  [[ $PS1 == *'133;A'* ]] || PS1=$'%{\e]133;A\a%}'"$PS1"$'%{\e]133;B\a%}'
fi
```

Con estas marcas también son exactos el aviso de fin de orden y el historial
de órdenes (véanse «Disparadores y aviso de fin de orden» e «Historial de
órdenes»).

### Imágenes en el terminal (sixel, kitty e iTerm2)

Los programas del servidor o de la shell local pueden mostrar imágenes
dentro del terminal con cualquiera de los tres protocolos habituales:
**sixel**, el **protocolo gráfico de kitty** y el de **iTerm2**. Vale para
SSH, Telnet, terminal local y puerto serie; en la vista dividida, cada panel
muestra las suyas.

- La imagen se queda en la celda donde estaba el cursor. El cursor avanza
  como en xterm con sixel (a la línea de debajo) y como en kitty o iTerm2
  con los otros dos (a la derecha de su última fila).
- Se desplaza con el texto y con el historial. Al cambiar el tamaño de letra
  conserva las celdas que ocupa.
- Desaparece al borrarse toda su zona visible (`clear`, Ctrl+L…), al caerse
  del historial, con **Limpiar historial** (las que estaban en el
  historial), con `reset` y al salir de la pantalla alternativa (vim, less…
  tienen las suyas). Si un programa borra solo una línea, la imagen sigue;
  el texto escrito encima se ve por encima de ella.
- Con el botón derecho sobre una imagen: **Copiar imagen** (al portapapeles,
  como imagen) y **Guardar imagen…** (en PNG).
- Las grabaciones (`.cast`) guardan las imágenes y el reproductor las
  muestra.
- Se quitan en **⚙ Ajustes → Terminal → Terminal: imágenes → Mostrar imágenes en el
  terminal (sixel, kitty, iTerm2)** (activado de fábrica). Desactivado, las
  imágenes se descartan y el terminal no anuncia que entiende sixel. Se
  sincroniza.

El terminal cuenta su tamaño en píxeles al pseudoterminal local y al
servidor SSH, como xterm o kitty, para que las herramientas sepan cuánto
mide una celda; también contesta a `CSI 14 t`, `CSI 16 t`, `CSI 18 t` y
XTSMGRAPHICS, y anuncia sixel en DA1. Con `TERM=xterm-256color` ninguna
herramienta adivina el protocolo, así que hay que decírselo:

```bash
chafa -f sixel foto.jpg      # o -f kitty, -f iterm; -s 40x20 fija el tamaño en celdas
img2sixel foto.jpg           # paquete libsixel-bin; -w 400 fija el ancho en píxeles
timg -ps foto.jpg            # sixel; -pk kitty, -pi iTerm2
```

Dentro de tmux:
- **sixel** funciona con tmux 3.4 o posterior compilado con sixel (como el
  de Ubuntu 24.04): tmux redibuja la imagen él mismo.
- **kitty e iTerm2** necesitan `set -g allow-passthrough on` en el
  `~/.tmux.conf` del servidor; tmux no sabe de esas imágenes, así que al
  redibujar puede taparlas. `chafa -f kitty` dentro de tmux usa marcadores
  Unicode, que GodRemote no entiende: ahí, mejor `chafa -f sixel`.

### Disparadores y aviso de fin de orden

**🛠 Herramientas → Disparadores**, en la barra superior (o «Disparadores»
en la paleta), gestiona reglas «cuando en la salida de un terminal aparezca
este texto, haz algo»:

- **Texto**: literal o, marcando *Comodines*, con `*` (cualquier texto) y
  `?` (un carácter); `\*` y `\?` son los signos tal cual. No distingue
  mayúsculas salvo que se pida. «Probar con» dice si una línea de ejemplo
  dispararía la regla.
- **Ámbito**: todos los terminales (también los locales), una carpeta (con las
  conexiones temporales que se abren con sus ajustes) o un equipo.
- **Avisar**: aviso en la barra de estado de la aplicación y marca ❗ en la
  pestaña si no se está mirando; *con campana* la marca es 🔔 y, si
  GodRemote no está en primer plano, pide atención en la barra de tareas.
- **Enviar un texto** (contestar `y` a una pregunta): hay que marcarlo y
  confirmarlo, y la regla queda señalada en la lista con «⚠ ENVÍA TEXTO».
  Se escribe como un snippet (un salto de línea es Intro). Cada respuesta se
  anuncia.
- **Enfriamiento**: segundos antes de que la regla pueda volver a dispararse
  en el mismo terminal (mínimo 2 s si envía texto).

Salvaguardas: lo que tecleas, pegas o envía un snippet o un disparador no
dispara nada (la línea en la que se escribe no se mira hasta que termina, y
lo que envía un disparador se ignora si reaparece en los 5 s siguientes).
Una regla que envía texto solo contesta a la línea donde espera el cursor,
cuando lleva un momento quieta: nunca a lo que pasa de largo en un listado
ni a una aplicación a pantalla completa. Solo contesta una regla por
pregunta, no se puede guardar una regla cuya respuesta contenga su propio
texto, y la que contesta más de 6 veces en un minuto queda en pausa en esa
pestaña.

**Órdenes largas**: en la misma ventana, «Avisar cuando termine una orden
que dure más de N s en una pestaña que no estoy mirando» (activado, 30 s).
Si la shell marca sus órdenes (OSC 133: fish 4, PowerShell en Windows
Terminal, bash o zsh con los fragmentos de «Navegar por las órdenes» o con la
integración de kitty, WezTerm, iTerm2…) el aviso es exacto y dice si terminó
con error. Si no, se deduce: se pulsó Intro,
pasó ese tiempo hasta la última salida y después hay silencio con el cursor
en algo que parece un indicador o una pregunta.

### Grabar y reproducir sesiones

- **🎬 Grabar**, en la cabecera de cada terminal (también en
  **🛠 Herramientas** y en la paleta), guarda la sesión con sus tiempos en
  **asciicast v2** (`.cast`, el formato de asciinema). Se graba lo que el
  terminal muestra y sus cambios de tamaño, no lo que se teclea. Empieza con
  lo que haya en pantalla, va a la carpeta de los registros y se detiene
  sola al llegar a 1 GB. En **⚙ Ajustes → Ficheros y registros → Registro de sesiones** se puede
  pedir que se graben siempre todas.
- **🛠 Herramientas → Reproducir una grabación…** abre un `.cast` propio o
  de asciinema (versiones 2 y 3) en una ventana; el menú lista las últimas
  grabaciones de la carpeta. Tiene reproducir/pausa (Espacio), volver al
  principio (Inicio), barra de posición (flechas: ±5 s), velocidad de 0,5× a
  8× y «Saltar silencios» (ninguna pausa dura más de 2 s, o lo que
  recomiende la grabación). El terminal se ve con el tamaño grabado,
  encogiendo la letra si no cabe. Se pueden abrir varias.

### Historial de órdenes

GodRemote recuerda las órdenes que ejecutas en cada equipo del árbol (los
terminales locales comparten un historial). El botón **🕘** de la cabecera
del terminal, **🛠 Herramientas → Historial de órdenes** o la paleta abren
una ventana con buscador: Intro o doble clic **escribe** la orden en el
terminal activo sin ejecutarla, Mayús+Intro (o ▶ Ejecutar) la ejecuta, y se
puede copiar o borrar. Las 40 últimas del equipo de la pestaña activa salen
también en la paleta («Historial»).

- Se anota lo que el terminal **muestra** al pulsar Intro, sin el indicador
  de la shell; nunca lo que se teclea. Una contraseña escrita sin eco no se
  guarda. Tampoco las respuestas a preguntas (líneas que acaban en `:`, `?`
  o `[s/N]`), lo tapado con asteriscos ni las órdenes que empiezan por un
  espacio.
- Con OSC 133 el indicador se conoce con exactitud y solo se anotan las
  órdenes de la shell. Sin él, el indicador es lo que había delante del
  cursor al empezar a teclear o, en último caso, se reconoce por su forma
  (`$ `, `# `, `> `…).
- En la misma ventana: dejar de recordar las de ese equipo, desactivar el
  historial entero, cambiar el máximo por equipo (500; de 20 a 5000) y
  borrar el de un equipo o todo. El de un equipo borrado del árbol se olvida
  al arrancar.

### Baúl de credenciales

**🔐 Baúl** guarda contraseñas, passphrases y secretos TOTP (los del segundo
factor) cifrados con una contraseña maestra. Además de crear, desbloquear,
bloquear y cambiar la contraseña:

- **Ver lo guardado…** lista cada secreto con su dueño (el equipo o la
  carpeta) y permite borrarlo. Para ver o copiar un valor hay que repetir la
  contraseña maestra. Los secretos de equipos que ya no existen se marcan y
  se pueden borrar de una vez. Ahí están también las credenciales guardadas
  (véase «Credenciales guardadas del baúl»).
- **Bloqueo**: en **⚙ Ajustes → Baúl y seguridad → Bloqueo del baúl** hay dos
  opciones:
  - **Bloquear el baúl tras [N] min sin actividad** (de fábrica, 15 minutos
    sin teclado ni ratón en GodRemote, también minimizado);
  - **Bloquear el baúl solo al cerrar GodRemote**: entonces nada más lo
    bloquea solo (GodRemote no mira la suspensión ni el bloqueo de
    pantalla).

  Bitwarden y las bases de KeePass se bloquean con el baúl. A mano se
  bloquea con **🔐 Baúl → Bloquear** o desde la paleta. Bloquear el baúl
  nunca cierra las sesiones abiertas. Los ajustes de versiones anteriores se
  leen igual: el bloqueo por inactividad desactivado equivale a «solo al
  cerrar».

### Desbloquear el baúl con este equipo

Guarda la contraseña maestra en el almacén seguro del sistema para no tener
que escribirla. Está desactivado de fábrica y se activa de dos formas:

- En los diálogos **🔐 Desbloquear baúl** y **🔐 Crear baúl de
  credenciales**, la casilla **Usar Windows Hello (huella, cara o PIN) la
  próxima vez** (en Linux, **Guardarla en el llavero del escritorio para no
  escribirla más**; en macOS, **Usar Touch ID la próxima vez**). Solo sale
  si el sistema lo permite. Al abrir el baúl con la contraseña, se activa
  (en Windows, Hello te pide confirmarlo una vez).
- En **⚙ Ajustes → Baúl y seguridad**, la opción **Desbloquear el baúl con
  Windows Hello (huella, cara o PIN)** (en Linux, **… con el llavero del
  escritorio**; en macOS, **… con Touch ID**): al marcarla, con el baúl
  abierto, se escribe la **Contraseña maestra** y se pulsa **Activar**. Si el
  sistema no lo permite (Windows Hello sin configurar, sin llavero…), sale
  desactivada y debajo se dice por qué.

Una vez activado:

- Cada vez que aparece **🔐 Desbloquear baúl** (al arrancar, o al
  desbloquear tras el bloqueo por inactividad) se le pide al sistema que lo
  abra (en Windows, en cuanto la ventana de GodRemote tiene el foco). Si
  falla o se cancela, el diálogo dice por qué, ofrece **🔓 Con Windows
  Hello** (**🔓 Con el llavero**, **🔓 Con Touch ID**) para reintentar y deja
  escribir la contraseña como siempre.
- **Olvidar en este equipo** (o desmarcar la casilla) borra lo guardado.
  Cambiar la contraseña maestra actualiza lo guardado, o lo borra si no
  puede; si lo guardado se ha quedado viejo porque se cambió en otro equipo,
  se avisa y se sustituye por la que se escriba.
- Junto a la casilla, una frase dice lo que se gana y lo que se cede: quien
  pueda usar tu sesión de este equipo podrá abrir el baúl. Es un ajuste de
  cada máquina: no se sincroniza.
- **Linux**: el llavero del escritorio (Secret Service), con `secret-tool`.
  Lo protege la sesión; no hay huella. Sin llavero, la opción sale
  desactivada con el motivo.
- **Windows**: Windows Hello como puerta de la aplicación; el secreto va
  cifrado con DPAPI en `vault-unlock.dpapi`, junto al baúl, y lo protege la
  cuenta de Windows.
- **macOS** (experimental): Touch ID o la contraseña del Mac, y el secreto
  en el llavero del usuario.

### Credenciales guardadas del baúl

Una contraseña (o passphrase) con nombre y, si se quiere, su usuario,
cifrada en el baúl, que pueden usar a la vez varios equipos y carpetas. Por
ejemplo, «Administrador del dominio» o «root producción».

- **Crearlas y gestionarlas**: **🔐 Baúl → Ver lo guardado… → Credenciales
  guardadas → ➕ Nueva credencial…**. Cada una tiene **✏** (renombrar,
  cambiar el usuario o la contraseña) y **🗑** (borrarla, avisando de qué
  equipos la usan, que vuelven a «Baúl o preguntar»). Pulsando «N equipos o
  carpetas» se ve quién la usa. **Mostrar** y **Copiar** piden repetir la
  contraseña maestra, como los demás secretos.
- **Usarlas**: en la ficha del equipo, fila «Contraseña» (o la passphrase de
  la clave), elige **Credencial del baúl** y luego la credencial. Lo mismo
  en la carpeta, en **✏ Editar carpeta… → Valores para los equipos de esta
  carpeta → Definir la autenticación SSH**.
- **Desde una ficha**: **Guardar como credencial del baúl…** crea una
  credencial con la contraseña del equipo (escrita o ya guardada), y el
  equipo pasa a usarla.
- **Reutilizar la contraseña ya guardada de otro equipo**: el desplegable de
  **Credencial del baúl** enseña arriba las **Credenciales con nombre** y
  debajo **Guardadas en otros equipos**, con la contraseña o passphrase que
  cada equipo o carpeta tiene guardada en el baúl.
  - Cada una sale con su nombre y `usuario@host`; si es de una carpeta, con
    cuántos equipos la heredan. Con nombres repetidos, con su ruta en el
    árbol («Cliente A / web»). El secreto nunca se enseña.
  - Con 8 o más, el desplegable lleva un buscador (por nombre, `usuario@host`,
    ruta, los equipos que heredan de una carpeta o `#etiqueta`: las del equipo
    o, en una credencial con nombre, las de quien la usa).
  - No salen las maestras de KeePass, los secretos TOTP ni las contraseñas
    del proxy, la sincronización o las carpetas compartidas. Los equipos que
    ya usan una credencial salen como esa credencial.
  - Al elegir una se proponen el **Nombre de la credencial** (el del equipo o
    la carpeta) y el **Usuario** (el del equipo de origen), y hay dos
    botones:
    - **Convertir en credencial compartida** (lo normal): crea la credencial
      en ese momento, el equipo de origen pasa a usarla y su copia propia se
      borra, para que no haya dos que se desincronicen. Cambiarla después la
      cambia en los dos. Elegir dos veces la misma no crea otra.
    - **Copiar solo la contraseña**: este equipo guarda su propia copia,
      independiente.
  - De los equipos de una carpeta compartida contigo o de una carpeta de
    inventario solo se puede copiar.
- **En el visor del baúl** (**🔐 Baúl → Ver lo guardado…**), la contraseña de
  cada equipo o carpeta lleva **Convertir en credencial…**: se piden nombre
  y usuario y el equipo pasa a usar la credencial, que ya se puede elegir en
  otros equipos.
- Convertir sigue un orden seguro: primero se crea la credencial, luego se
  guarda el árbol con el equipo de origen apuntando a ella y solo entonces se
  borra su copia propia. Si algo falla a mitad, el equipo nunca se queda sin
  contraseña (como mucho quedan dos copias iguales, y se avisa).
- La ficha guarda solo el identificador, así que cambiar la credencial la
  cambia en todos los que la usan. Si el equipo no tiene usuario, se usa el
  de la credencial.
- Vale para SSH (contraseña y passphrase), SFTP, FTP, RDP (integrado y
  externo, salvo `mstsc`) y VNC. En Telnet no aplica: GodRemote no teclea
  contraseñas en Telnet.
- Con el baúl bloqueado, conectar o reconectar un equipo que la usa pide
  antes desbloquearlo. Con **Continuar sin baúl** se preguntan el usuario y
  la contraseña.
- Lo que se teclea cuando falla no se ofrece guardar: la credencial se
  cambia en el baúl.
- No viaja en las carpetas compartidas, ni al publicar ni al recibir. La
  sincronización la lleva junto con el baúl.
- El diagnóstico de conexión dice «Contraseña: de la credencial «X» del
  baúl»; el nombre se oculta al ocultar nombres.

### Claves privadas pegadas en el baúl

Una credencial del baúl puede guardar, además de una contraseña, **el texto de
una clave privada**: no hace falta ni generarla ni tener un fichero suelto en
el disco.

- En la ficha del equipo, con **Autenticación ➡ Clave privada**, se elige
  entre **En un fichero** y **Pegada en el baúl**. Con la segunda, un
  desplegable lista las claves que ya hay en el baúl y el botón **🔑 Pegar una
  clave…** abre un formulario con el nombre de la clave y un cuadro donde
  pegar su texto. Mientras se escribe, GodRemote dice de qué clave se trata
  («ssh-ed25519, cifrada (OpenSSH)») y su huella, o por qué el texto no vale.
  Si está cifrada, pide su passphrase y comprueba que la abre antes de guardar
  nada. Al guardar la ficha, la clave pasa al baúl cifrada y el equipo la usa.
- En **🔐 Baúl ➡ Ver lo guardado…**, el botón **🔑 Pegar una clave privada…**
  crea una igual sin pasar por ninguna ficha; cada clave se puede **Mostrar**
  (tras repetir la contraseña maestra, como siempre), **Copiar la clave**,
  renombrar o cambiar (✏) y borrar (🗑), y se ve cuántos equipos la usan.
- **Varios equipos pueden usar la misma clave**: cambiarla en el baúl la
  cambia en todos.
- Se admiten OpenSSH, PEM y PuTTY (`.ppk`). Al conectar, la clave sale del
  baúl **en memoria**: no se escribe en disco, ni en un fichero temporal, ni
  pasa por la línea de órdenes.
- Como las demás credenciales del baúl, **no viaja en las carpetas
  compartidas** (sí en la sincronización, que lleva el baúl entero) y **no
  aparece en el informe de diagnóstico**: allí solo se dice «Clave privada:
  pegada en el baúl, en la credencial «…»».

### Contraseñas de KeePass

En la ficha del equipo, la fila «Contraseña» (o la passphrase de la clave
privada) ofrece **Baúl o preguntar** (lo de siempre), **Credencial del
baúl**, **De KeePass** o **De Bitwarden**. Con KeePass:

- Se indica el fichero `.kdbx` (📂) y, si la base lo usa, un fichero de
  clave.
- **Elegir entrada…** abre la ventana «Entradas de “base”»: pide la
  **Contraseña maestra de la base de KeePass** (con la casilla **Guardarla en
  el baúl de GodRemote**, sin marcar de fábrica) y deja buscar por título,
  grupo, usuario o `#etiqueta` (las que tengan en KeePass la entrada y sus
  grupos).
- Se guarda el identificador de la entrada, así que se puede renombrar o
  mover en KeePass. La ficha enseña su ruta, «Grupo / Título».
- **Si la entrada trae TOTP, usarlo como segundo factor** usa el TOTP de la
  entrada, salvo que el equipo tenga su propio secreto en «Segundo factor».
- Con clave privada, la contraseña de la entrada se usa como passphrase de
  la clave.
- Lo mismo en **✏ Editar carpeta… → Valores para los equipos de esta carpeta
  → Definir la autenticación SSH**.

Al conectar:

- La primera vez se pregunta «Contraseña maestra de la base de KeePass
  “x.kdbx”». Se recuerda mientras GodRemote siga abierto y el baúl no se
  bloquee, y se puede guardar en el baúl.
- Si el equipo no tiene usuario, se usa el de la entrada.
- Vale para SSH, SFTP, FTP, RDP (integrado y cliente externo, salvo `mstsc`)
  y VNC. En la barra de estado sale «Credenciales leídas de KeePass (“…”)».
- Si la base no está, la contraseña maestra no vale o la entrada ya no
  existe, sale «No se ha podido usar KeePass: …» y se pregunta como siempre.
- GodRemote nunca escribe en el `.kdbx`.

La ruta del `.kdbx` se sincroniza como texto, igual que la de una clave
privada, y las bases que falten en un equipo se anotan en «Últimos avisos».
En las carpetas compartidas la referencia a KeePass no se publica ni se
acepta, y la copia de seguridad no incluye el `.kdbx`. En **Ver lo
guardado…** del baúl, la contraseña maestra guardada aparece como «KeePass:
x.kdbx — Contraseña maestra de KeePass».

### Contraseñas de Bitwarden

Como con KeePass, el usuario, la contraseña y el código TOTP de un equipo
pueden salir de una entrada de Bitwarden (o de un servidor propio, como
Vaultwarden). GodRemote usa la herramienta oficial `bw` y solo lee: nunca
cambia el baúl de Bitwarden. No habla con el servidor por su cuenta ni usa
`bw serve`, que abre una API local sin autenticación.

- **Preparar `bw`**: instálalo (`npm install -g @bitwarden/cli`) e inicia
  sesión una vez en un terminal con `bw login`; con un servidor propio,
  antes `bw config server https://tu-servidor`. GodRemote no inicia la
  sesión, porque puede pedir la verificación en dos pasos: si no la hay, lo
  dice y ofrece **Abrir un terminal con «bw login»** (en una pestaña de
  terminal local; al terminar, **Reintentar**).
- **⚙ Ajustes → Baúl y seguridad → Bitwarden → Herramienta bw**: la ruta de `bw` (o 📂 para
  elegirla); vacía, la del PATH. Es de cada máquina y no se sincroniza.
  **Comprobar** enseña la versión, el servidor, la cuenta y si está
  bloqueado; si lo desbloqueó GodRemote, aparece **Bloquear Bitwarden**.
- **Elegir la entrada**: en la ficha del equipo, la fila «Contraseña» (o la
  passphrase de la clave privada) → **De Bitwarden** → **Elegir entrada…**.
  Lo mismo en **✏ Editar carpeta… → Valores para los equipos de esta carpeta
  → Definir la autenticación SSH**.
  - Se abre «Credenciales de Bitwarden». Si Bitwarden está bloqueado, pide
    antes la contraseña maestra.
  - Después, un buscador por nombre, usuario o dirección. Solo salen las
    entradas de inicio de sesión, con su usuario y sus direcciones; nunca la
    contraseña. **🔄** trae lo último del servidor (`bw sync`).
  - En la ficha se guardan solo el identificador de la entrada y su nombre,
    así que se puede renombrar o mover en Bitwarden.
  - **Si la entrada trae TOTP, usarlo como segundo factor** (en SSH) usa su
    clave TOTP (base32 u `otpauth://`): GodRemote calcula el código y
    contesta solo al segundo factor, salvo que el equipo tenga su propio
    secreto en «Segundo factor».

Al conectar (SSH, SFTP, FTP, RDP —integrado y cliente externo, salvo
`mstsc`— y VNC):

- Se lee la entrada una sola vez y se usa su contraseña (con clave privada,
  como passphrase) y su usuario, si la ficha no tiene. En la barra de estado
  sale «Credenciales leídas de Bitwarden («…»)».
- Si Bitwarden está bloqueado, se pide su contraseña maestra en un diálogo de
  GodRemote, sin opción de guardarla. Una entrada marcada en Bitwarden para
  volver a pedir la contraseña maestra la pide cada vez que se usa.
- Si algo falla, sale «No se ha podido usar Bitwarden: …» con el motivo y se
  pregunta la contraseña como siempre.

GodRemote ejecuta `bw lock` cuando se bloquea su baúl (también por
inactividad), tras los mismos minutos sin actividad si no hay baúl abierto, y
al cerrarse. En las carpetas compartidas la referencia a Bitwarden nunca se
publica ni se acepta. Cómo se tratan la contraseña maestra y la llave de
sesión de `bw`, en «Seguridad».

### Elevar a root en el terminal

En la cabecera de un terminal SSH conectado está **⬆ Elevar a root**: escribe
`sudo -i` **por la sesión que ya está abierta**, sin abrir otra conexión.

- Si `sudo` no pide contraseña (o ya tenía la suya guardada), la shell de root
  se abre sin más. Si la pide, GodRemote la pide en una ventana —como el modo
  sudo del explorador— y la manda **por la entrada del propio sudo**, que la
  lee con el eco apagado: nunca va en una línea de órdenes ni en un fichero, y
  **no se guarda** en ningún sitio. Tampoco pasa por la grabación de macros,
  ni por la difusión, ni por el historial de órdenes, ni por el registro de la
  sesión. Si sudo deja de esperarla con la ventana abierta (`passwd_timeout`),
  la ventana se quita sola, no se escribe nada y se dice en la barra de
  estado.
- Para saber de verdad si la shell es de root no se adivina leyendo el
  indicador: se le pregunta con `id -u`, cuya respuesta solo puede ser un
  número. Por eso en el terminal se ven las dos líneas que GodRemote escribe
  (`sudo -p … -i` y el `printf` de la comprobación).
- Mientras la pestaña está como root, la cabecera lo avisa con **⚠ root** y
  hay un botón **⬇ Salir de root**, que escribe `exit`. El aviso también
  desaparece cuando se sale a mano (con `exit`, `logout` o Ctrl+D) y al
  reconectar.
- **🗗 Otra consola aquí** desde una pestaña como root abre la nueva con el
  usuario de siempre.
- Si el usuario no tiene sudo, si la contraseña no vale o si no se puede
  averiguar qué ha pasado, se dice claro en la barra de estado (con lo que
  haya escrito sudo, recortado y sin caracteres de control) y **el terminal se
  queda como estaba**.
- El botón no sale en un terminal local, en Telnet ni en el puerto serie, y
  queda apagado mientras una aplicación ocupa el terminal (un editor,
  `htop`…).

### Soltar ficheros sobre la pestaña de un terminal

Suelta ficheros o carpetas del explorador del sistema **sobre la pestaña de un
terminal SSH** y se suben **a la carpeta en la que está el terminal** (la
misma que se usa para «Seguir al terminal»). Mientras se arrastra por encima
se ve un recuadro con la ruta de destino.

- La subida va por el mismo camino que la del explorador: una sesión SFTP
  **sobre la conexión SSH que ya tiene el terminal** (no se abre otra) y las
  mismas órdenes de subida, con su progreso bajo la cabecera, su **🗙** para
  cancelar cada una y la misma pregunta de qué hacer cuando el destino ya
  existe (**Sobrescribir**, **Continuar donde se quedó**, **Omitir**, y «hacer
  lo mismo con el resto»).
- Al terminar se dice **qué se subió y a qué carpeta**.
- Si la shell no dice en qué carpeta está, **no se adivina**: se pregunta y se
  ofrece la carpeta de inicio.
- En un terminal local, en Telnet o en el puerto serie no se acepta el
  arrastre.

### Terminal local

**💻 Terminal local** abre la shell elegida en **⚙ Ajustes → Terminal → Terminal
local** (por defecto, la del sistema). La flecha de al lado ofrece las demás
shells encontradas en el equipo —PowerShell, cmd, WSL y Git Bash en Windows;
bash, zsh, fish… en Linux y macOS— para abrir una en una sola pestaña. En
los ajustes también se puede escribir cualquier orden, por ejemplo
`wsl.exe -d Ubuntu`.

### SFTP: seleccionar, errores y sudo

**Seleccionar varios con el ratón.** En las listas del explorador (este
equipo, el servidor de la pestaña y el de la izquierda; también en FTP, que
comparte explorador):

- **Arrastrar por el hueco** de la lista dibuja un rectángulo de selección y
  marca lo que toca. Con **Ctrl** o **Mayús** al empezar, se suma a lo que
  ya había. Arrastrar **desde encima de un fichero** sigue siendo arrastrar
  y soltar para transferirlo.
- **Mayús+clic** marca el rango desde lo último pulsado, **en el orden en
  que se ve** (la lista ordenada y filtrada, no el orden interno). El ancla
  no se mueve, así que el rango se puede estirar y encoger. **Ctrl+clic**
  suma y quita de uno en uno, y **Mayús+Ctrl+clic** suma el rango.
- **Ctrl+A** marca todo lo que se ve en ese panel; **Escape**, o un clic en
  el hueco, lo desmarca.
- El clic derecho actúa sobre la selección: si la entrada pulsada no estaba en
  ella, pasa a ser lo único marcado. En el hueco la desmarca: ese menú es el
  de la carpeta que se ve.

**Cuáles son los errores.** Cuando una operación deja fallos, el aviso de
abajo sale subrayado y **se puede pulsar**: abre **«Qué ha fallado»**, con
cada fichero y su error y un botón **Copiar** que lo lleva todo al
portapapeles. Al pasar el ratón por el aviso ya se ven los primeros
motivos, y **con un solo fallo el motivo sale directamente en el aviso**
(«No se ha copiado nada, 1 con error: Permiso denegado»). Eliminar varios
elementos ya no se detiene en el primer fallo: borra lo que puede y guarda
el motivo de cada uno. Lo que escriben los servidores se recorta y se le
quitan los caracteres de control.

**Elevación con sudo.** En un panel que enseñe un servidor por SFTP, el
botón **sudo** de la barra de herramientas enciende el modo: se abre otro
`sftp-server` **como root** por la misma conexión SSH y **todo lo que hace
ese panel** va por él (listar, entrar, leer, escribir, borrar, renombrar,
permisos y las transferencias). Mientras está encendido se ve **⚠ con
sudo** junto al nombre del servidor y el botón queda resaltado; se apaga
con el mismo botón.

- Si `sudo` no pide contraseña para el `sftp-server`, se enciende sin
  preguntar, aunque la pida para lo demás. Si la pide también para eso,
  GodRemote la pide en una ventana y la manda por la entrada estándar, nunca
  en la línea de órdenes ni en un fichero. **No se guarda**: se usa para abrir
  la sesión y se olvida. Al apagar el modo no queda nada.
- Si el usuario no tiene sudo, si sudo no le deja ejecutar el `sftp-server`,
  si la contraseña no vale o si en el equipo no está el `sftp-server` de
  OpenSSH, se dice claro y el explorador se queda como estaba. En FTP el botón
  no aparece.
- Las copias entre los dos paneles llevan el modo de cada panel. La copia a
  un servidor que no esté abierto en un panel («🔀 Copiar a otro
  servidor…») **no** usa sudo: abre su propia sesión y escribe como el
  usuario.

**Editar, seguir y comparar como root.** Con el modo sudo encendido en un
panel, lo que se abre desde él con **📝 Editar aquí**, **📜 Seguir** o **🔍
Comparar con el otro panel…** va también como root (y «Editar un fichero
remoto…» de la paleta, con ese explorador delante). Con el modo apagado todo
va con el usuario de la conexión: nada se eleva por su cuenta.

- **Se ve siempre**: la cabecera lleva la marca **⚠ como root** y la pestaña
  empieza por **⚠ root**, también en su propia ventana. En una comparación, la
  marca está solo en el lado que lo es.
- **No se vuelve a pedir la contraseña** mientras el panel siga elevado. Si el
  modo se apaga o se cae la conexión, sudo la pide otra vez cuando haga falta
  (al guardar, al copiar, al volver a seguir), y la pregunta dice para qué
  fichero y en qué equipo. Si falla no se repite sola.
- **Al guardar** se conservan el dueño, el grupo, los permisos, el contexto de
  SELinux, las ACL y los atributos extendidos. O queda el fichero nuevo entero
  o se queda el viejo: uno de root nunca se sobrescribe en el sitio. Un enlace
  simbólico sigue siendo un enlace.
- **Si se pierde la conexión o se apaga sudo** con cambios sin guardar, lo
  escrito sigue en la pestaña, se dice, y **Guardar** vuelve a pedir permiso.
- Cerrar el explorador no cierra lo que se abrió desde él: la sesión de root
  dura hasta cerrar el último de esos ficheros. Apagar el modo sudo sí la
  corta para todos.
- Un fichero seguido como root no se reabre solo: su pestaña vuelve
  **parada**, con **▶ Seguir como root**.

### SFTP: soltar, permisos, reanudar y sincronizar

- **Soltar dentro de una carpeta**: al arrastrar algo de un panel al otro, la
  carpeta que queda bajo el puntero se resalta (con el color de selección, un
  recuadro y su icono abierto 📂) y lo que se suelte va **dentro de ella**, sin
  tener que entrar primero. Junto al puntero se ve siempre adónde va:
  `fichero.txt ➡ 📂 informes`.
  - Si el puntero no está sobre una carpeta (sobre un fichero, en el hueco de
    la lista o en cualquier otro sitio del panel), se suelta en la carpeta que
    ese panel está viendo, como siempre: entonces se resalta el panel entero y
    junto al puntero sale su ruta completa.
  - Vale para todo lo que ya se podía arrastrar: subir, descargar, copiar
    entre dos servidores, en SFTP y en FTP, y con el panel izquierdo puesto en
    otro servidor. Con varios elementos marcados, van todos a la misma
    carpeta.
  - Un **enlace que apunta a una carpeta** se ve como carpeta y también vale:
    lo que se suelte acaba donde lleve el enlace, porque el destino lo
    resuelve el servidor. Un enlace a un fichero (🔗) no es destino.
  - Lo demás no cambia: el progreso, la cancelación, la pregunta de qué hacer
    si el destino ya existe y el detalle de los errores («Qué ha fallado»),
    que es por donde sale, por ejemplo, una carpeta de destino sin permiso de
    escritura.
- **Arrastrar y soltar**: suelta ficheros o carpetas del explorador del
  sistema sobre la pestaña SFTP y se suben a la carpeta remota que estás
  viendo, con el progreso y la cancelación de siempre.
- **Permisos**: la lista remota muestra los permisos (`rwxr-xr-x`). Clic
  derecho → **Permisos…** abre las nueve casillas y el valor en octal o en
  texto; en una carpeta se puede aplicar también a todo su contenido.
- **Si el destino ya existe**, se pregunta fichero a fichero (también dentro
  de las carpetas): **Reanudar** continúa desde donde se quedó cuando el
  destino es más pequeño que el origen, **Sustituir** u **Omitir**, con la
  opción de aplicarlo a todos.
- **Sincronizar…** compara la carpeta local con la remota (con sus
  subcarpetas, por tamaño y fecha) y enseña el **plan** antes de tocar nada:
  qué se sube, qué se descarga, qué está igual y qué existe solo en un lado.
  Hay tres modos —local → remoto, remoto → local y en los dos sentidos— y
  una casilla aparte, desmarcada, para **borrar** del destino lo que sobra
  (solo en los modos de un sentido, con el número de ficheros a la vista).
  Las copias conservan la fecha, de modo que una segunda pasada no encuentra
  nada que hacer.

### SFTP: copiar entre servidores, comparar carpetas y marcadores

- **Otro servidor en el panel izquierdo**: el panel izquierdo enseña
  **🖥 Este equipo** o, si se elige en el botón de su cabecera, otro servidor
  guardado: cualquier equipo SSH o SFTP del árbol, y FTP en la edición
  completa.
  - El selector tiene la búsqueda del árbol, también por `#etiqueta` (Intro
    abre el primero que coincide) y pone arriba **⭐ Favoritos** y **🕘
    Recientes**.
  - Se conecta como al abrir su SFTP: saltos, proxy de salida, huella del
    servidor, baúl, KeePass o Bitwarden y segundo factor.
  - Empieza en la carpeta inicial del equipo o, mientras GodRemote siga
    abierto, en la última que se vio de él.
  - En ese panel funciona lo mismo que en el derecho: navegar, la ruta,
    **➕📁**, **✏**, **🗑**, **🔒 Permisos…**, los marcadores de ese equipo,
    ordenar y filtrar.
  - **🖥 Este equipo**, en el mismo selector, devuelve el panel a este
    equipo. Si hay copias en marcha con el servidor de la izquierda, el
    selector lo avisa y se cancelan al cambiar. Cerrar la pestaña cierra las
    dos conexiones.
  - La pestaña se llama «izquierda 🔀 derecha» y su texto emergente dice los
    dos equipos. Al reabrir las pestañas y en los espacios de trabajo se
    recuerdan el equipo del panel izquierdo y las carpetas de los dos.
- **Copiar entre los dos servidores**: con **⬅ Copiar** y **Copiar ➡**, con
  el menú del botón derecho o arrastrando de un panel al otro.
  - Va a la carpeta que se ve en el otro panel o, si se suelta encima de una
    carpeta de su lista, dentro de ella. Los datos pasan por este equipo en
    flujo, sin fichero temporal.
  - Si los dos paneles enseñan **el mismo equipo guardado** (dos conexiones
    al mismo servidor), no se deja copiar una carpeta dentro de sí misma ni
    dentro de una subcarpeta suya —sería una copia sin fin— ni a la carpeta
    de la que sale: se avisa y no se empieza nada.
  - Tiene progreso, **Cancelar**, **Reanudar** y las preguntas de siempre si
    el destino ya existe (**Reanudar**, **Sustituir** u **Omitir**, para uno
    o para todos), y las carpetas van con todo su contenido.
  - Un fichero que falla (sin permiso en el destino, un nombre que no vale)
    no detiene la copia. Al acabar se dice cuántos fallaron y, al pasar el
    ratón por el resultado, cuáles y por qué.
  - Funciona SFTP⇄SFTP y, en la edición completa, SFTP⇄FTP y FTP⇄FTP.
  - **🔀 Copiar a otro servidor…** (menú del botón derecho del panel
    derecho, con este equipo a la izquierda) abre ese mismo selector: el
    servidor elegido aparece a la izquierda, se va a la carpeta de destino y
    se pulsa **⬅ Copiar** o se arrastra.
  - **Comparar…** y **Sincronizar…** salen desactivados, con su
    explicación, mientras hay otro servidor a la izquierda: son entre este
    equipo y el servidor de la derecha.
- **Ordenar y filtrar**, en cada lista (este equipo, el servidor de la
  derecha y el de la izquierda): **Nombre**, **Tamaño** y **Fecha** ordenan;
  pulsar otra vez invierte el orden, y las carpetas van siempre primero.
  **Filtrar por nombre…** deja a la vista lo que coincide.
- **Comparar…** (botón del panel local) compara la carpeta local con la
  remota, con sus subcarpetas, sin tocar nada.
  - En lugar de los paneles se ve una lista, o un **Árbol**, con los grupos
    **Solo en local**, **Solo en el servidor**, **Distintos** (por tamaño o
    fecha), **No se comparan** (enlaces, ficheros especiales, fichero en un
    lado y carpeta en el otro) e **Iguales** (oculto de fábrica). Se filtra
    por grupo y por nombre.
  - **Comparar también el contenido (SHA-256)** calcula la suma de los
    ficheros que están en los dos lados con el mismo tamaño: aquí
    leyéndolos y en el servidor con `sha256sum`, por la misma conexión SSH.
    Así aparecen los que tienen igual tamaño y fecha pero distinto
    contenido, y los que solo cambian de fecha. Se puede cancelar y tiene un
    tope de 5000 ficheros y 8 GB por lado.
  - Al elegir un elemento se ven sus datos en cada lado y los botones para
    copiarlo hacia el servidor o hacia aquí (**⬆ Copiar al servidor**,
    **⬇ Sustituir en local**…); en una carpeta se copia lo que falta o
    difiere dentro. La copia conserva la fecha, así que después el elemento
    sale como igual.
  - **⟳ Volver a comparar** repite el recorrido y **✖ Cerrar la
    comparación** vuelve a los paneles.
- **Marcadores**: la **⭐** al final de la barra de ruta marca la carpeta que
  se está viendo, con nombre opcional; si ya está marcada (estrella dorada),
  deja cambiarle el nombre o quitarla. El menú **🔖** de al lado los lista
  para ir a ellos, con ✏ para renombrar y 🗑 para quitar.
  - Los del panel remoto son del equipo: se guardan con él, viajan con la
    sincronización y se publican, saneados, en las carpetas compartidas (en
    las que sigues son de solo lectura).
  - Los del panel local son de esta máquina: van en sus ajustes y no se
    sincronizan.
  - Como mucho 40 por equipo (y 40 locales).

### SFTP: editar y seguir al terminal

- **📝** abre el fichero remoto seleccionado con el editor de tu equipo (el
  asociado en el sistema, o el que indiques en **⚙ Ajustes → Ficheros y
  registros**, por ejemplo
  `code -w` o `notepad`). Cada vez que lo guardes se sube solo; el panel
  muestra los ficheros en edición y cuándo se subieron. Si el fichero ha
  cambiado también en el servidor, no se pisa: se enseñan el tamaño y la fecha
  de cada lado y eliges **Subir la mía**, **Traer la del servidor**,
  **Comparar** o **Decidir luego**. Si al comparar los dejas iguales, no queda
  nada que decidir. La copia de este equipo no se borra mientras tenga cambios
  sin subir. Para editarlo dentro de GodRemote, véase «Editor de ficheros
  remotos».
- Un panel SFTP abierto desde un terminal (**📂 SFTP**) puede **seguir al
  terminal**: va a la carpeta en la que esté la shell. Necesita que la shell
  la anuncie en el título de la ventana (lo hace el `bash` de Debian, Ubuntu
  o Fedora tal como viene) o con la secuencia OSC 7.
- **💻 Abrir terminal aquí** (clic derecho en una carpeta del servidor, o en el
  hueco de la lista para la que se ve) abre un terminal en esa carpeta por la
  misma conexión, sin volver a entrar. También en el panel izquierdo cuando
  enseña otro servidor; no en FTP. Entra con el usuario normal aunque el panel
  esté en modo sudo, y cerrar el explorador no lo corta.
- **📋 Copiar la ruta** (en los dos lados) copia la ruta entera de lo pulsado
  o, en el hueco, la de la carpeta que se ve. Con varios elegidos, una por
  línea.

### SFTP: si se corta la conexión

Un explorador que se queda sin conexión vuelve a conectar solo, como los
terminales: el mismo ajuste (**⚙ Ajustes → Conexiones**), las mismas esperas y
los mismos motivos para no insistir. Mientras tanto la pestaña sigue como
estaba:

- **Lo dice ahí mismo**: «Reconectando en 4 s (intento 2 de 6)», con
  **Cancelar**, **⟳ Reconectar** y **Diagnosticar**, y deja ver en gris lo
  último que enseñaba el servidor. El panel de este equipo sigue funcionando.
  Con un servidor en cada panel, cada uno tiene su aviso y vuelve por su
  cuenta; el de la izquierda ofrece también **🖥 Volver a este equipo**.
- **Al volver están las mismas carpetas**, con su orden, su filtro y lo
  marcado que siga existiendo. Si la carpeta ya no está, se enseña la más
  cercana y se dice.
- **Si hay que escribir la contraseña o un código, no insiste** ni saca
  preguntas: queda el botón. Con el baúl bloqueado, espera a que lo
  desbloquees.
- **El que se abrió desde un terminal** espera a que vuelva el terminal y va
  otra vez por su conexión.
- **Lo que tengas abierto con 📝 Editar sigue vigilado**: lo que guardes
  durante el corte se sube al volver.
- **Las subidas y descargas cortadas** no se repiten solas: quedan como
  fallidas, con **Repetir** (o **Repetir las que fallaron**), que deja
  **Reanudar** donde se cortaron. Una sincronización o una copia entre
  servidores se vuelven a pedir en su sitio.
- **El modo sudo no vuelve solo**, y se dice: hay que encenderlo otra vez.

Al reabrir las pestañas, en los espacios de trabajo y con `Ctrl+Mayús+Z`, cada
explorador vuelve también a las carpetas en las que estaba.

En FTP y FTPS no se reintenta solo, porque el corte no se nota hasta que se
usa: entonces conecta otra vez sin salir de la carpeta, o se pide con **🔄
Reconectar** en el menú de la pestaña.

### Seguir un fichero del servidor

Clic derecho en un fichero del explorador SFTP (en los **dos paneles**,
también en el de este equipo) → **📜 Seguir**. Se abre **una pestaña**, como la
de un terminal, que va enseñando lo que se le añade al fichero, con los
colores de las reglas de resaltado del terminal (⚙ Ajustes → Resaltado y
enlaces).

**Cada fichero, su pestaña.** Se llama `fichero · equipo`, se renombra
(**✏ Renombrar…**), se mueve de sitio, se desacopla en su propia ventana
(**Desacoplar en una ventana**) y se cierra; **Ctrl+Mayús+Z** vuelve a abrir
la última que se cerró. Pedir otra vez el mismo fichero del mismo equipo lleva
a la pestaña que ya está abierta, no abre otra. Al cerrarla se corta su
conexión. El punto de color dice cómo va: verde mientras se sigue, gris si se
ha dejado de seguir, rojo si falló.

Lleva un **filtro por texto** (solo se ven las líneas que lo contienen, sin
distinguir mayúsculas ni tildes; al quitarlo vuelven todas, porque nada se
tira), **⏸ Pausa** / **▶ Seguir** (en pausa deja de moverse pero lo que llega
se sigue guardando, y dice cuántas líneas esperan), el recuento de líneas con
su tope, **📋 Copiar** y **💾 Guardar…** (al portapapeles o a un fichero de
este equipo, lo que se ve con el filtro puesto), **🗑 Vaciar** e **Ir al
final**. **✖ Dejar de seguir** (también en el menú de la pestaña) corta la
lectura y deja a la vista lo recibido; **🔄 Reconectar** la retoma desde el
final del fichero.

Un fichero seguido **entra en los espacios de trabajo** y vuelve a abrirse al
arrancar si está puesto reabrir las pestañas de la última vez; se vuelve a
leer desde **el final del fichero**, no lo que había en pantalla. Si se seguía
como root, su pestaña vuelve parada.

Se lee por SFTP desde el desplazamiento al que se había llegado, **sin
ejecutar ninguna orden en el servidor**: la ruta viaja como argumento del
protocolo y nunca pegada en una línea de shell. Si se cae la conexión se dice
allí mismo, se vuelve a conectar sola y **se sigue desde donde iba** (eso es
lo que se pierde al teclear `tail -F` en un terminal). Si lo que falla es la
contraseña o la clave, o cancelas la pregunta, no insiste: lo dice y espera a
**🔄 Reconectar**. Uno seguido como root se para y lo dice: queda **▶ Seguir
como root**. Si al volver el servidor ha cambiado de clave, se dice y se deja
de seguir: **🔄 Reconectar** enseña las dos huellas. Si el fichero se trunca, o
desaparece y vuelve (lo han rotado), se dice y se empieza de nuevo, como hace
`tail -F`.

Ajuste: ⚙ Ajustes → **Ficheros y registros** → «Seguir ficheros» → *Líneas que
se guardan de cada fichero seguido* (de fábrica 5000; se olvidan las más
viejas y se dice cuántas).

### Comparar dos ficheros

Dos caminos:

- Clic derecho en un fichero → **🔍 Comparar con el otro panel…**. Se compara
  con el fichero marcado en el otro panel o, si no hay ninguno marcado, con el
  del mismo nombre.
- En **Comparar…** (carpetas), al elegir un fichero que está en los dos lados:
  **🔍 Ver las diferencias…**.

Se abre **una pestaña** (como la de seguir: se renombra, se mueve y se
desacopla en su ventana) que los pone enfrentados, con los números de línea de
cada lado y las líneas marcadas por color (distintas, solo a la izquierda,
solo a la derecha), y resume cuántas hay de cada clase. Desde ahí se copia de
un lado al otro: **➡/⬅ Copiar el fichero entero…** (deja el destino con los
mismos bytes del origen) o, eligiendo una línea distinta de la lista, **➡/⬅
Copiar este bloque…** (solo ese tramo, dejando el resto del destino escrito
como estaba). Antes de guardar se comprueba que el fichero no haya cambiado en
el servidor desde que se leyó.

Los dos ficheros se leen con lo del editor integrado y sus mismos límites, y
con los finales de línea ya normalizados: un fichero con CRLF y otro con LF
**no salen enteros como distintos**; que estén escritos de forma distinta se
dice aparte.

Una comparación **no entra en los espacios de trabajo** ni se reabre al
arrancar: son dos ficheros, cada uno con su equipo, y es una consulta del
momento. Al guardar un espacio se dice cuáles se quedan fuera y por qué.

### Avisar si cambia un fichero del servidor

GodRemote puede mirar cada cierto tiempo un fichero de un servidor y avisar si
alguien lo toca. Se llega de tres maneras:

- en el explorador SFTP, clic derecho en el fichero → **👁 Vigilar los
  cambios…** (solo en equipos guardados con SSH);
- menú **🛠 Herramientas → 👁 Ficheros vigilados…** (entre paréntesis, cuántos
  hay);
- la paleta de órdenes → **Ficheros vigilados**, que también se puede poner en
  la barra de arriba (**⚙ Ajustes → Menú**).

En la ventana **👁 Ficheros vigilados** se añaden con **➕ Vigilar otro
fichero…**, y de cada uno se elige *Equipo*, *Fichero del servidor*, *Mirarlo
cada* (de 30 segundos a 24 horas) y *Avisar* (en la barra de estado, con un
aviso del sistema, o las dos cosas). Cada fila tiene **▶ Mirar ahora**, el
lápiz para editarlo, la papelera para quitarlo y una casilla para dejarlo en
pausa sin borrarlo.

Se comparan **la fecha, el tamaño y la suma SHA-256 del contenido**, así que
también se nota un cambio que deje el fichero exactamente igual de grande. De
los ficheros de más de 4 MB solo se miran la fecha y el tamaño, y la ventana lo
dice. El aviso cuenta qué fichero, de qué equipo y qué ha cambiado («de 20 B a
42 B», «ha cambiado el contenido»); también avisa si el fichero desaparece o
deja de poder leerse, y cuando vuelve.

**🔍 Ver qué cambió** abre la pestaña de comparar con la copia anterior a la
izquierda y el fichero del servidor a la derecha. Para eso GodRemote guarda una
copia del fichero (hasta 4 MB) en su carpeta de datos, solo para tu usuario; si
todavía no hay copia, lo dice en vez de fallar.

Se mira **solo por SFTP, sin ejecutar ninguna orden en el servidor**. Las
miradas corren con GodRemote abierto, aunque esté minimizado, y si un equipo
pide una contraseña que no está en el baúl la mirada **no se queda esperando**:
se anota el motivo y se sigue. Si el servidor rechaza la contraseña guardada,
no se vuelve a enviar en cada mirada, porque podría bloquear la cuenta: se
prueba otra vez cuando la cambias o con **▶ Mirar ahora** (la de KeePass o de
Bitwarden, solo así: desde fuera no se nota que la has corregido). Si iba con
un código de un solo uso, que puede haberse gastado en otro sitio, se prueba
una vez más antes de parar. Y si el servidor no contesta que no, sino que corta
la conexión al recibirla, como hace cuando está en mantenimiento, se vuelve a
probar sola una vez por hora, más o menos. Al abrir GodRemote, las que estén
pendientes esperan a que contestes al baúl. La lista vive en `vigilados.json`,
en la carpeta de datos y solo para tu usuario: **no se sincroniza ni viaja en
las carpetas compartidas**, así que una carpeta que te comparta otra persona
nunca puede colar una ruta vigilada.

### Copias programadas de carpetas

**🕘 Copias programadas** se abre desde la paleta de órdenes («Copias
programadas de carpetas») o en ⚙ Ajustes → **Ficheros y registros** → «🕘
Copias programadas…».

**➕ Nueva copia programada…** pide *Nombre*, *Equipo* (uno del árbol),
*Carpeta del servidor*, *Carpeta de este equipo*, *Sentido* (del servidor a
este equipo, de este equipo al servidor, o en los dos sentidos), *Cada*
(minutos, con su lectura en claro: «cada día», «cada 12 h») y *Lo que sobra*
(«Borrar en el destino lo que ya no está en el origen», solo en un sentido).
Cada tarea se activa y desactiva con su casilla, se edita (✏), se elimina
(🗑), se lanza a mano con **▶ Ejecutar ahora** y se para con **⏹ Cancelar**;
debajo se ve cuándo fue la última pasada y cómo fue.

Las pasadas se hacen con GodRemote abierto, aunque esté minimizado. Cada una
abre su propia conexión, compara las dos carpetas y copia lo que haga falta con
el plan de sincronización de siempre. En cuanto sabe lo que va a copiar lo dice
en la barra de estado («copiando N ficheros (X MB)…»), así que una copia grande
no arranca sola sin que se vea; mientras corre se ve su progreso. **Dos pasadas
de la misma tarea nunca se solapan.** Si falla, se avisa por donde avisan las
comprobaciones programadas del panel de estado. Las preguntas de la conexión
(una contraseña que no está en el baúl, la clave de un servidor desconocido) se
contestan que no y se cuentan en el resultado («falta una contraseña (¿está
bloqueado el baúl?)»): **nunca se queda esperando a nadie**. Si el servidor
rechaza la contraseña guardada, tampoco se vuelve a enviar en cada pasada: como
en los ficheros vigilados, se prueba otra vez cuando la cambias o con **▶
Ejecutar ahora**. Al abrir GodRemote, las que estén pendientes esperan a que
contestes al baúl (abrirlo o «Ahora no»).

Las rutas locales son de cada máquina, así que las tareas se guardan con los
ajustes de este equipo y **no se sincronizan** con los demás.

### FTP y FTPS (solo en la edición completa)

- **➕ Sesión → Protocolo: FTP**: **Host**, **Puerto** (21, o 990 con FTPS
  implícito), **Usuario** o la casilla **Anónimo** (entra como `anonymous`,
  sin contraseña) y **Cifrado**:
  - **FTPS explícito (AUTH TLS) — recomendado** (de fábrica). Si el servidor
    no admite TLS, no se sigue en claro.
  - **FTPS implícito (puerto 990)**.
  - **Sin cifrar (la contraseña viaja en claro)**.
- **Contraseña**: en el baúl, **De KeePass** o **De Bitwarden**, como en los
  demás equipos. Si no hay ninguna, se pregunta al conectar y se puede
  guardar; si el servidor la rechaza, se vuelve a preguntar. Con una entrada
  de KeePass o Bitwarden, **Usuario** puede quedar vacío: se usa el de la
  entrada (si no trae, se pregunta). La autenticación que define una carpeta
  es la de SSH: un equipo FTP hereda de su carpeta el usuario, no la
  contraseña.
- **Sin cifrar**: antes de enviar la contraseña aparece **FTP sin cifrar**,
  con **Conectar sin cifrar**, **Cancelar** y **No volver a avisar para este
  equipo** (esa elección no se publica en las carpetas compartidas). Con
  **Anónimo** no se avisa.
- **Certificado**: si lo firma una autoridad conocida para ese nombre, no se
  pregunta nada. Si no (autofirmado, de otro nombre, caducado…), se pregunta
  como en RDP, con el motivo y la huella (**Confiar y conectar**). Queda
  recordado y, si cambia, la conexión se para y se pregunta con las dos
  huellas (véase «Cuando un servidor cambia de clave»).
- Los canales de datos también van cifrados y reanudan la sesión TLS del de
  control, como exige vsftpd con `require_ssl_reuse`.
- **El explorador** es el mismo que el de SFTP:
  - listar; subir y bajar carpetas enteras con progreso y **Cancelar**;
  - **Reanudar** (`REST`/`APPE`);
  - crear carpeta, renombrar y eliminar;
  - **🔒 Permisos…** con `SITE CHMOD` (si el servidor no lo admite, se
    desactiva);
  - arrastrar y soltar, **Sincronizar…**, **Comparar…**, marcadores y
    **📝 Editar** con el editor de este equipo;
  - otro servidor (SFTP o FTP) en el panel izquierdo y copiar entre los dos,
    también con **🔀 Copiar a otro servidor…**.
- **No están**, porque necesitan SSH: **📝 Editar aquí**, **💻 Abrir terminal
  aquí**, **📜 Seguir**, **🔍 Comparar con el otro panel…**, **👁 Vigilar los
  cambios…**, el modo sudo, **Comparar también el contenido (SHA-256)** (sale
  desactivada, con su explicación) y seguir al terminal.
- **Modo pasivo**: `EPSV`, o `PASV` si el servidor no lo tiene. De `PASV`
  solo se usa el puerto: el canal de datos se abre siempre con el mismo
  servidor. Así no hay «rebote FTP» y valen los servidores detrás de NAT.
- Funciona a través de **saltos SSH** (cada canal de datos sale del último
  salto) y del proxy de salida.
- Abre hasta tres conexiones para poder navegar mientras se transfiere; si el
  servidor no admite tantas, se turnan.
- **Para depurar**: `GODREMOTE_FTP_TRACE=1` escribe las órdenes en la salida
  de errores (nunca la contraseña).

### Editor de ficheros remotos

Para tocar un fichero de configuración sin depender de un editor de este
equipo, GodRemote lo abre en una pestaña propia:

- **Desde el explorador SFTP**: clic derecho en el fichero → **📝 Editar
  aquí** (**📝 Editar** sigue abriéndolo con el editor de este equipo).
- **Desde la paleta de órdenes**, con un terminal SSH o un explorador SFTP
  como pestaña activa: «Editar un fichero remoto…» pide la ruta, completa o
  `~/…`, y propone la carpeta en la que está el terminal.
- **La pestaña** se llama «fichero · equipo». Usa la conexión de la pestaña de
  origen (abre otro canal SFTP sobre ella, sin volver a autenticarse); si esa
  conexión se ha cerrado, abre la suya con las credenciales del equipo.
- **Edición**: letra y colores del terminal, números de línea y «Lín. N,
  col. M». Deshacer y rehacer con `Ctrl+Z`, `Ctrl+Mayús+Z` o `Ctrl+Y`. Tab
  inserta la sangría que usa el fichero (tabuladores o N espacios, detectada;
  se cambia en «Sangría:»), Mayús+Tab la quita e Intro conserva la de la
  línea. Con varias líneas seleccionadas, Tab y Mayús+Tab sangran o quitan
  la sangría de todas. Doble clic selecciona una palabra y triple clic la
  línea. Resaltado sencillo, elegido por el nombre del fichero o por su `#!`
  y que se cambia en «Resaltado:»: Shell, YAML, JSON, «TOML / INI / conf»,
  «Genérico (# y //)» y «Sin resaltado».
- **Ficheros grandes**: hasta 4 MB. Solo se maquetan y resaltan las líneas
  que se ven: abrir, desplazarse, escribir, seleccionarlo todo o deshacer va
  igual de rápido con 4 MB que con un fichero pequeño (con uno de 4 MB, abrir
  tarda unos 30 ms y cada pulsación, menos de 1 ms). Deshacer guarda los
  cambios, no copias del texto.
- **Buscar** (`Ctrl+F` o **🔍 Buscar**): Intro o F3 va a la siguiente y
  Mayús+Intro o Mayús+F3 a la anterior; muestra «N de M» y tiene la casilla
  «Mayúsculas». La casilla «Reemplazar» añade **Reemplazar** y **Reemplazar
  todo**. Esc cierra la barra y deja seleccionado lo encontrado.
- **Ir a línea** (`Ctrl+G` o **Ir a línea…**): `línea[:columna]`.
- **Clic derecho**: **Cortar**, **Copiar**, **Pegar** y **Seleccionar
  todo**, con sus atajos, desactivando lo que no aplique (copiar sin
  selección, pegar con el portapapeles vacío). El clic derecho dentro de lo
  seleccionado no deshace la selección.
- **Guardar** (`Ctrl+S` o **💾 Guardar**):
  - Escribe un temporal junto al fichero, con su dueño y permisos, y lo
    renombra encima. Si el servidor no lo permite (carpeta sin permiso de
    escritura, servidor que no renombra), sobrescribe el fichero y lo avisa.
    Uno de root no se sobrescribe: se dice y se queda como estaba.
  - Conserva la marca BOM, los finales de línea LF o CRLF (si están
    mezclados, no los toca) y el salto final o su ausencia.
  - Si el fichero cambió en el servidor desde que se cargó (tamaño o fecha),
    pregunta: **Sobrescribir**, **Recargar** (se pierde lo local) o
    **Cancelar**.
  - **Como root**: desde un explorador con el modo sudo encendido (véase
    «SFTP: seleccionar, errores y sudo»).
- **⟳ Recargar** vuelve a leer el fichero y pregunta antes si hay cambios.
- **Indicadores**: «•» en la pestaña y «Modificado» en la cabecera si hay
  cambios sin guardar; punto rojo si el último guardado perdió la conexión.
- **Si se cae la conexión, el texto no se pierde**: **⟳ Reintentar** vuelve a
  conectar, y **Guardar una copia en este equipo…** lo escribe en un fichero
  que solo puede leer el usuario.
- **Cerrar una pestaña con cambios, o salir de GodRemote**, pregunta
  **Guardar**, **Descartar** o **Cancelar** (**Guardar todos** / **Descartar
  todos** si hay varias). Las pestañas de editor no se reabren al arrancar.
- **No se abren aquí**, con un mensaje que sugiere **📝 Editar**: ficheros de
  más de 4 MB, binarios (con bytes nulos), los que no son UTF-8, los que
  tienen líneas de más de 20 000 bytes, carpetas y ficheros especiales.

### Importar equipos y copia de seguridad

**⚙ Ajustes → Sincronización y copias → Importar equipos o hacer una copia…**:

- **OpenSSH**: un equipo por cada `Host` de `~/.ssh/config`, con su
  `HostName`, `User`, `Port`, `IdentityFile` y `ProxyJump` (como saltos).
- **PuTTY**: el fichero `.reg` que da
  `reg export HKCU\Software\SimonTatham\PuTTY\Sessions putty.reg`; en
  Windows, también directamente las sesiones guardadas en el equipo.
- **MobaXterm**: el fichero de «Export all sessions to file» o
  `MobaXterm.ini`; se importan SSH, SFTP, Telnet, RDP y VNC, con sus
  carpetas.

Lo importado queda en una carpeta nueva del árbol. Las contraseñas no se
importan.

La **copia de seguridad** guarda en un solo fichero los equipos, el baúl
(cifrado, tal cual), los ajustes, los snippets, los túneles del gestor, las
vistas guardadas, los espacios de trabajo, los temas y, si se quiere,
las claves de la carpeta de GodRemote. Al restaurarla se guarda antes la
configuración actual, por si hay que volver atrás.

### Sincronizar la configuración entre tus equipos

![Sincronización de la configuración a través de una carpeta replicada](docs/sincronizacion.png)

**⚙ Ajustes → Sincronización y copias → Sincronización entre mis equipos…** (también en la paleta y,
una vez activa, pulsando el indicador 🔄 de la barra de estado). Elige una
carpeta que ya repliques entre tus equipos (Dropbox, OneDrive, Syncthing, una
unidad de red, un repositorio que gestiones tú) y una contraseña de
sincronización, la misma en todos.

- En la carpeta hay un único fichero, `godremote-sync.json`, cifrado con
  Argon2id + XChaCha20-Poly1305 y comprimido: no se lee nada, ni nombres de
  equipos ni usuarios.
- **Se sincronizan** los equipos y carpetas (con sus etiquetas, favoritos y
  marcadores SFTP; de las carpetas de inventario, solo su definición), las
  vistas guardadas, los snippets, los túneles del gestor, los espacios de
  trabajo, los temas del usuario, los ajustes y el baúl.
- **No se sincronizan** las claves privadas ni las bases de KeePass (solo su
  ruta, como texto; si en un equipo no existe, se anota en «Últimos avisos»
  y al conectar sale el error de siempre), los registros, las grabaciones,
  el historial de órdenes, los recientes, las huellas TLS aceptadas ni los
  ajustes propios de cada máquina (editor, shell local, registro de sesiones,
  proxy, perfil de red en uso, servidor X, navegador tunelizado, agente SSH y
  su ruta, herramienta `bw`, teclado del RDP, marcadores SFTP locales, copias
  programadas, barra de título, modo presentación, desbloqueo del baúl con el
  sistema y si las versiones nuevas se instalan solas).
- **Cuándo**: al arrancar (en cuanto hay contraseña), a los pocos segundos de
  cambiar algo aquí o en la carpeta, cada cierto tiempo (5 minutos de
  fábrica) y con **🔄 Sincronizar ahora**. También con la ventana
  minimizada.
- **Cómo se fusiona**: a tres bandas, elemento a elemento y campo a campo,
  con lo último acordado como base. Si solo cambió un lado, gana ese; dos
  cambios en campos distintos del mismo equipo se quedan los dos; los
  borrados se propagan y no resucitan. Ninguna hora decide nada, así que
  los relojes desajustados no importan.
- **Conflictos**: si los dos lados cambiaron lo mismo de forma distinta (o
  uno borró lo que el otro cambió), se pregunta: **Lo mío** o **Lo de la
  carpeta**, uno a uno o todos a la vez. Mientras no elijas, cada lado
  conserva lo suyo.
- **Copia previa**: antes de aplicar en este equipo cambios llegados de
  fuera se guarda `antes-de-sincronizar-….json` en la carpeta de GodRemote
  (las 10 últimas). Se restauran desde «Importar y copias de seguridad».
- **El baúl** viaja como un bloque, cifrado con su contraseña maestra: la
  sincronización nunca ve un secreto. Si cambió en un solo lado, el otro lo
  recibe. Si cambió en los dos, con el baúl abierto se combinan secreto a
  secreto (y se pregunta por los que choquen); con el baúl cerrado queda
  como conflicto hasta que lo abras o te quedes con uno entero. Si el de la
  carpeta tiene otra contraseña maestra, se pide para combinarlos.
- **La contraseña de sincronización** se guarda en el baúl; con el baúl
  cerrado vive solo en memoria y se pide.
- **Si algo va mal**: con el fichero a medias o la carpeta sin montar se
  reintenta solo, sin tocar nada; con la contraseña equivocada o el fichero
  dañado se dice claro, sin tocar nada; si dos equipos escriben a la vez, el
  que pierde lo nota y reenvía lo suyo; y de las copias «en conflicto» que
  deje el servicio de sincronización se avisa y se pueden borrar. Si el dañado
  es un fichero de este equipo, no se sincroniza y se dice cuál es; una vez
  apartado, lo que tenía no cuenta como borrado: los demás equipos lo
  conservan y aquí vuelve de la carpeta.
- **Se pueden actualizar de uno en uno**: un equipo con una versión anterior
  no enseña lo que aún no conoce, pero lo deja en la carpeta, y le aparece al
  actualizarse.
- **Cambiar la contraseña o reparar un fichero dañado**: escribe la nueva y
  pulsa **Reescribir la carpeta con lo de este equipo…**; en los demás
  equipos, escribe la nueva.

### Compartir una carpeta de equipos con compañeros

**⚙ Ajustes → Sincronización y copias → Carpetas compartidas con compañeros…** (o la paleta).

- **Publicar**: elige una carpeta tuya, el fichero de destino (en un recurso
  al que lleguen tus compañeros) y una contraseña compartida. Se publican
  sus equipos y subcarpetas con dirección, usuario, ruta de la clave,
  saltos, notas, colores, etiquetas y marcadores SFTP. **No se publican**
  contraseñas ni nada del baúl, órdenes al conectar, túneles, reenvío del
  agente o de X11, autorrelleno TOTP, «saltarse el proxy», favoritos, la
  opción de tmux, el permiso para los algoritmos SSH antiguos, la referencia a
  KeePass, a Bitwarden o a una credencial guardada del baúl, «No volver a
  avisar» del FTP sin cifrar, carpetas de inventario ni equipos de puerto
  serie. Se vuelve a publicar con **Publicar ahora** o sola al cambiar la
  carpeta, y nunca pisa un fichero que no sea una publicación anterior suya.
- **Suscribirse**: ruta del fichero y contraseña. La carpeta aparece en el
  árbol como «👥 Nombre (compartida)», de solo lectura: puedes conectar
  (también con todos a la vez), abrir SFTP, leer sus notas (**📃 Ver notas**),
  ejecutar en sus equipos y duplicar un equipo (la copia sale fuera de la
  carpeta y ya es tuya), pero no editar, mover, borrar ni crear dentro. Con
  **Mi usuario** y **Mi autenticación** (clave privada o agente) usas lo tuyo
  en sus equipos SSH sin tocar lo publicado. Se actualiza sola (se mira cada
  30 segundos); sin conexión se usa la última copia. **Dejar de seguir…**
  quita sus equipos o los deja como carpeta tuya.
- Si un equipo compartido desaparece, sus pestañas abiertas siguen
  funcionando (se avisa), pero no se guardan para reabrirse al arrancar. Si
  le cambian la dirección, el puerto o el protocolo, se avisa y se olvida la
  contraseña que tuvieras guardada para él.
- Las carpetas que sigues no entran en tu sincronización. Si sigues la misma
  desde dos equipos tuyos, las credenciales guardadas valen en ambos.
- Las contraseñas de las carpetas compartidas se guardan en el baúl; con el
  baúl cerrado se piden.

### Idioma

La interfaz está en español y en inglés. De fábrica usa el idioma del sistema
operativo (español si el sistema está en español, catalán, gallego, euskera o
asturiano; inglés en cualquier otro caso) y se cambia en **⚙ Ajustes →
General → Idioma**, al momento y sin reiniciar. Los nombres de los temas integrados,
los ficheros de configuración y lo que ya esté escrito en un terminal o en un
registro no cambian con el idioma.

### Aviso de versión nueva y Acerca de

Como mucho una vez al día, al arrancar y también con GodRemote abierto, se
pregunta a `github.com` cuál es la última versión publicada. Si hay una más
nueva, GodRemote la descarga y la instala al cerrarse (véase [Actualizarse
solo](#actualizarse-solo)). Si esa parte está apagada, o tu copia no puede
actualizarse sola, la barra de estado dice «⬆ Versión X disponible».

- Si la consulta falla, se reintenta a los 15 minutos, a la hora y luego
  cada 6 horas. Al volver de la suspensión, si tocaba preguntar, se pregunta
  al cabo de un minuto.
- Con el programa abierto se vuelve a leer `version.json` cada minuto: si
  otra instancia (por ejemplo, la portátil y la instalada, que comparten la
  carpeta de datos) ya ha visto una versión nueva, esta también avisa. La
  versión vista solo baja si una consulta hecha más de diez minutos después ya
  no la encuentra: es que se ha retirado.
- El certificado de github.com se comprueba con las autoridades de Mozilla y
  también con las del sistema (almacén de Windows, llavero de macOS,
  `/etc/ssl` en Linux): así funciona tras un proxy de empresa que inspecciona
  HTTPS.

En **⚙ Ajustes → General → Actualizaciones**, junto a **Avisar cuando haya una versión
nueva**, están el botón **Comprobar ahora** (pregunta al momento, también
con el aviso desactivado) y una línea de estado. Por ejemplo:

- «Última comprobación: hoy a las 10:32 — tienes la última versión
  (0.10.1)»;
- «Hay una versión nueva: 0.11.0 (tienes la 0.10.1)»;
- «No se pudo comprobar: certificado no válido: emitido por una autoridad
  desconocida (¿un proxy de la empresa que inspecciona HTTPS?)».

Debajo van el detalle técnico, la hora del último intento y la del
siguiente.

**⚙ Ajustes → Acerca de** (o «ℹ Acerca de» en la paleta, que abre los ajustes
en esa categoría) muestra el icono, la versión, la edición y la librería SSH, el autor, la licencia
(GPL-3.0-or-later) y los enlaces a la página del proyecto y a las descargas.
**✨ Novedades de esta versión** abre la pestaña de las novedades. El botón
**Buscar actualizaciones** pregunta en el acto; el resultado sale ahí mismo y
también actualiza `version.json` y la barra de estado.

La edición «SSH reforzada» no hace esta consulta ni descarga nada. En los
ajustes y en «Acerca de» lo explica con una frase y un enlace a las descargas;
allí el botón **Buscar actualizaciones** abre esa página en el navegador.

### Actualizarse solo

Cuando el aviso encuentra una versión nueva, GodRemote la descarga en segundo
plano, la comprueba y la deja lista. **Nunca se cierra ni se reinicia por su
cuenta**, porque cortaría tus sesiones: la versión nueva se instala cuando lo
cierras tú. Es cosa de la edición completa.

La barra de estado dice cómo va («Descargando la 0.17.0… 43 %», «⬆ Versión
0.17.0 lista»), y la descarga sale también en el [panel de
actividad](#panel-de-actividad), donde se puede parar: ninguna ventana la
vuelve a descargar por su cuenta hasta que se abra otra vez GodRemote. Al
pulsar el aviso se abre la ventana **Versión nueva**:

- **Actualizar y volver a abrir** cierra GodRemote, con las preguntas de
  siempre si hay sesiones abiertas o ficheros sin guardar, instala la versión
  nueva y lo abre otra vez con las pestañas que tenías, aunque no tengas
  puesto reabrirlas al arrancar. No vuelven las de conexiones sin guardar,
  contenedores, comparaciones ni ficheros abiertos en el editor.
- **Ver los cambios** abre en el navegador la página de esa versión.
- **Saltar esta versión** hace que ninguna ventana vuelva a hablar de ella
  hasta que haya otra. En los ajustes puedes cambiar de idea con **Volver a
  ofrecerla**.

Se usa el mismo paquete del que salió tu copia:

| Tu copia | Cómo se actualiza |
|----------|-------------------|
| Instalador de Windows | Con el instalador nuevo, al cerrar la última ventana de GodRemote. |
| `.zip` de Windows, `.tar.gz` de Linux y macOS | Se cambia el ejecutable donde está. Tiene que seguir llamándose `GodRemote`, y tiene que poderse escribir en su carpeta. |
| Aplicación de macOS | Se cambia entera por la de la imagen de disco nueva. Si no se puede (por ejemplo, porque la has abierto desde la propia imagen), la imagen queda descargada y la ventana te ofrece abrirla para arrastrarla a Aplicaciones. |
| Paquete `.deb` | Se descarga sola, pero instalarla necesita permisos de administrador: **Abrir un terminal** deja escrita la orden `sudo apt install …`, para que la leas y pulses Intro. |
| Compilada por ti | Solo avisa. |

**Qué se comprueba.** Con cada versión se publica un fichero firmado que dice
qué paquetes trae, cuánto miden y su suma SHA-256. GodRemote lleva dentro la
clave pública de quien lo publica, y sin esa firma no usa nada de lo que le
llega. Después mira que la versión sea posterior a la que tienes y que el
paquete mida y sume lo que dice el fichero, al descargarlo y otra vez justo
antes de instalarlo. Con el `.deb` y la imagen de disco, esa segunda
comprobación se hace al pulsar el botón. Solo descarga por HTTPS de
`github.com` y `githubusercontent.com`.

**Si algo sale mal, te quedas como estabas.** Antes de cambiar el programa se
comprueba que el nuevo funciona en tu equipo, y el anterior se guarda a su
lado hasta que el nuevo lleva unos segundos abierto. Si al usar **Actualizar y
volver a abrir** el nuevo no se puede abrir, o se cierra nada más abrirse,
vuelve el de antes y la ventana dice por qué, una sola vez. GodRemote no lo
intenta más de dos veces por su cuenta: a partir de ahí decides tú, con
**Volver a intentarlo**. (Con el instalador de Windows el cambio lo hace él;
si no termina, también se dice.)

Además:

- Si falla la descarga, se reintenta a los 15 minutos, a la hora y luego cada
  6 horas.
- Una versión recién creada tarda un rato en tener sus paquetes. Mientras
  tanto se lee «⬆ Versión 0.17.0, publicándose» y se vuelve a mirar cada 15
  minutos.
- Con varias ventanas de GodRemote abiertas, la descarga una sola. Si una la
  instala al cerrarse, las demás lo dicen y siguen con la versión que tenían.
  Saltarla o parar la descarga en una vale en todas. Al cerrar se vuelve a
  mirar el ajuste: si se ha apagado en otra, no se instala nada que no hayas
  pedido.

En **⚙ Ajustes → General → Actualizaciones** hay dos casillas. Con
**Descargarla e instalarla sola** apagada, GodRemote solo avisa, y la descarga
si se lo pides con **Descargar y actualizar**; es de cada equipo y no se
sincroniza. Con **Avisar cuando haya una versión nueva** apagada no hace
ninguna de las dos cosas por su cuenta. Si tu copia no puede actualizarse
sola, ahí mismo se explica por qué.

### Novedades de cada versión

La primera vez que abres una versión sale una pestaña, **✨ Novedades**, con lo
que trae: por grupos, una o dos frases por mejora y dónde está cada cosa.
Espera a que contestes al baúl y a que se reabran las pestañas de la última
vez, y se queda delante. Si has abierto GodRemote para otra cosa (un equipo en
la línea de órdenes, un enlace o un espacio de trabajo), sale detrás, con su
punto en color hasta que la mires.

- Es una pestaña como las demás: se mueve, se lleva a su propia ventana y se
  cierra, y al cerrarla vuelves a la que tapaba. No se reabre al arrancar, no
  entra en los espacios de trabajo y `Ctrl+Mayús+Z` no la recupera.
- Si te has saltado versiones, están las de todas las que te faltan: la más
  nueva desplegada y las anteriores, plegadas debajo.
- Para volver a verla: **⚙ Ajustes → Acerca de → ✨ Novedades de esta
  versión**, o «Novedades» en la paleta de órdenes. La orden también se puede
  poner en la barra de arriba.
- El texto va dentro del programa, en el idioma de la interfaz: no se descarga
  nada. Al final hay un enlace a la lista completa de cambios, en GitHub.
- La edición «SSH reforzada» no enseña lo que solo lleva la completa.
- En una instalación nueva no sale. La última versión cuyas novedades has
  visto se guarda en `novedades.json`, en la carpeta de datos.

### Avisos del sistema operativo

GodRemote ya cuenta en su barra de estado lo que va pasando, pero eso solo se
ve con la ventana delante. Con los **avisos del sistema operativo** el
escritorio enseña una notificación aunque GodRemote esté minimizado o detrás
de otra ventana.

Se configuran en **⚙ Ajustes → General → Avisos del sistema operativo**:

- **Avisar también fuera de la ventana, con el escritorio** (activado de
  fábrica).
- **Solo cuando la ventana de GodRemote no está delante** (activado de
  fábrica): mientras estás delante ya lo cuenta la barra de estado.
- **Avisar de:** *Cuando termina una orden larga*, *Cuando salta un
  disparador*, *Cuando avisa una comprobación, una copia programada o un
  fichero vigilado*, *Cuando termina una transferencia de ficheros* y *Cuando
  se pierde una conexión*. Cada uno se activa por separado; el de las
  comprobaciones vale también para las demás alertas del panel de estado.
- **🔔 Probar el aviso**: enseña un aviso de ejemplo para ver cómo lo pinta
  este escritorio.

El aviso lleva el nombre (de la pestaña, del equipo, del fichero vigilado o de
la copia programada) y qué ha pasado, y nada más. **Al pulsarlo, GodRemote se
trae al frente y se abre la pestaña que lo provocó**, si la hay. Diez avisos
iguales seguidos son uno solo (el mismo texto no se repite en un minuto) y,
como mucho, salen cinco por minuto: una ráfaga no llena el escritorio.

En Linux se usa el escritorio por D-Bus con la herramienta que haya:
`notify-send` (paquete `libnotify-bin`), que además sabe decir si has pulsado
el aviso, y si no `gdbus` (viene con GLib), que al menos lo enseña. Si no hay
ninguna de las dos o no hay sesión de escritorio, GodRemote se calla y lo dice
en los ajustes. En Windows se usa el globo del área de notificación, que
Windows 10 y 11 enseñan como una notificación y guardan en el centro de
actividades. En macOS se usa `osascript`.

### Felicitación de Navidad y de Año Nuevo

En estas fiestas, la primera vez que se abre cada día, GodRemote felicita a su
manera, con una animación de unos 11 segundos a ventana completa:

- **Del 20 al 31 de diciembre de 2026** entra por SSH en el polo norte y
  compila un árbol de Navidad hecho de código, mientras nievan ceros y unos.
- **Del 1 al 9 de enero de 2027** el año pasa de `11111101010` a
  `11111101011`, y suben cohetes que estallan en caracteres.

Se quita con cualquier tecla o con un clic. Lo que se pulse para quitarla no
le llega al terminal ni a lo que haya detrás, que mientras tanto sigue
funcionando. Abajo, **No volver a mostrar** la apaga del todo, la de Navidad y
la de Año Nuevo. Mientras duran las fechas se puede ver otra vez desde la
paleta de órdenes (`Ctrl+Mayús+P` → «Ver la felicitación de Navidad» o «Ver la
felicitación de Año Nuevo»).

No sale si se abre con un destino (un enlace o la línea de órdenes), en modo
presentación o si ya se está escribiendo; con la ventana minimizada, espera a
que se vea. Si una conexión pregunta algo, se quita al momento. No se repite
otros años, no tiene sonido y no conecta con nada.

### Informes de fallo

Si GodRemote se cierra solo —o se le cae una tarea de fondo sin llevarse la
aplicación— deja un informe en `informes/` del directorio de datos con la
fecha, la versión y la edición, el sistema, el hilo, el mensaje y el lugar del
fallo, y la traza si la hay. **No se envía a ninguna parte**: se queda en tu
equipo.

Al volver a abrir, si hay informes nuevos, la barra de estado lo dice con un
aviso discreto —**⚠ GodRemote falló la última vez**— que abre la ventana
**Informes de fallo**, con **📋 Copiar**, **🗑 Borrar**, **🗑 Borrar todos** y
un botón para abrir la carpeta; la cruz de al lado quita el aviso sin abrir
nada. Están también en **⚙ Ajustes → General → Informes de fallo**.

El informe lleva lo justo: el mensaje se recorta a 500 caracteres, la traza a
80 líneas, el informe entero a 16 KiB, y las rutas personales se sustituyen
(`~`, `<datos>`). No se vuelca el estado del programa ni nada del baúl. Se
guardan los **10** informes más recientes, y como mucho 3 por sesión (para que
una tarea de fondo que falle en bucle no llene la carpeta). En las versiones
publicadas la traza puede traer solo direcciones: el ejecutable va sin
símbolos.

### Snippets y atajos

Un snippet es un texto o una serie de órdenes con nombre que se envía al
terminal activo. **⚡ Snippets** los lista (con su atajo al lado) y permite:

- **Nuevo snippet…**: nombre, texto y atajo. Cada salto de línea es Intro; si
  el texto no acaba en salto de línea, queda escrito a la espera de que lo
  completes. `\e`, `\t` o `\x03` representan teclas especiales.
- **Grabar tecleando en el terminal activo**: lo que teclees hasta pulsar
  **Detener** se guarda como snippet.
- **Gestionar snippets y atajos…**: editar, lanzar y eliminar.

Para asignar un atajo, pulsa **Asignar…** y a continuación la combinación de
teclas. Vale cualquiera con Ctrl o Alt y las teclas de función (F1–F12),
solas o con Mayús, también con el Ctrl de la derecha (véase «Paleta de
órdenes y atajos»); no valen una letra sola, Ctrl+C, Ctrl+V y Ctrl+X ni las
combinaciones de una acción de **⚙ Ajustes → Teclado y ratón**, y dos snippets no
pueden compartir atajo. Los atajos actúan cuando el teclado está
en un terminal conectado, y tienen prioridad sobre lo que esa combinación
signifique en la shell (por eso convienen Ctrl+Alt+letra, Ctrl+Mayús+letra o
las teclas de función, que no chocan con nada).

En el texto se pueden usar **variables**, que se sustituyen al lanzarlo:
`{{host}}`, `{{usuario}}`, `{{puerto}}`, `{{nombre}}`, `{{fecha}}` y
`{{hora}}`. Con `{{?Servicio}}` o `{{?Servicio=nginx}}` se pide un dato (con
su valor por defecto) antes de enviarlo. Con la difusión activa, cada
terminal recibe el snippet con sus propios datos. Lo que vaya entre llaves
dobles y no sea una variable (`docker ps --format '{{.Names}}'`) se deja
como está.

### Escribir en varios terminales a la vez

El botón **📡 Difusión** de la cabecera de cada terminal abre sus opciones:

- **Escribir a la vez en varios terminales** la activa.
- **En todos los terminales abiertos**, o **solo en los que elija**,
  marcándolos en la lista.

Con la difusión activa, lo que teclees, pegues o lances con un snippet en un
terminal del grupo se envía también a los demás: escribes `hola` y aparece
en todos. Mientras escribes para varios, el terminal lleva un marco de color,
la cabecera dice en cuántos estás escribiendo y sus pestañas cambian de
color. Un terminal que no está en el grupo sigue funcionando por separado.
La difusión se desactiva sola al cerrar la aplicación. **🔌 Conectar con
todos** puede encenderla por ti con los equipos de una carpeta, cuando han
acabado de conectar.

## Dónde se guardan los datos

En el directorio de configuración del usuario (`~/.config/godremote` en
Linux, `%APPDATA%\godremote` en Windows; se puede cambiar con la variable
`GODREMOTE_HOME`):

| Fichero | Contenido |
|---------|-----------|
| `sessions.json` | Árbol de equipos, con sus etiquetas, favoritos, colores, marcadores SFTP y referencias a KeePass, a Bitwarden y a las credenciales guardadas del baúl, y la definición de las carpetas de inventario. **No contiene secretos.** |
| `vault.json` | Contraseñas, passphrases, secretos TOTP y credenciales guardadas (nombre, usuario y contraseña), cifrados (también las contraseñas maestras de KeePass que se guarden). |
| `vault-unlock.dpapi` | Solo en Windows, con «Desbloquear el baúl con este equipo»: la contraseña maestra, cifrada con DPAPI. En Linux y macOS va en el llavero del sistema. |
| `keys/` | Claves generadas o importadas desde la aplicación. |
| `themes/` | Temas del usuario. |
| `settings.json` | Tema elegido y demás ajustes, entre ellos los atajos de teclado (`teclado`), el keepalive, los disparadores, los del panel de estado y sus comprobaciones programadas (`panel_estado`) y los marcadores SFTP locales (`marcadores_locales`). |
| `vistas.json` | Vistas guardadas del árbol. Se sincroniza y entra en la copia de seguridad. |
| `espacios.json` | Espacios de trabajo: pestañas, vista dividida, túneles y panel de cada uno (identificadores, nombres y rutas; sin secretos). Se sincroniza y entra en la copia de seguridad. |
| `recientes.json` | Últimas conexiones y secciones plegadas de arriba del árbol. Es de este equipo: no se sincroniza ni entra en la copia. |
| `inventarios.json` | Estado de las carpetas de inventario en este equipo (última actualización, último error, máquinas paradas). No se sincroniza ni entra en la copia. |
| `instancia.sock` | Solo mientras hay una ventana abierta, en Linux y macOS: el canal por el que otra invocación le pasa sus destinos (si la ruta es demasiado larga, va en `$XDG_RUNTIME_DIR`). En Windows, `instancia` guarda el nombre de la tubería. |
| `state.json` | Pestañas abiertas al cerrar (para reabrirlas, con su sesión de tmux si la tenían y, en el explorador, el equipo del panel izquierdo y las carpetas). |
| `version.json` | Cuándo se consultó bien por última vez si hay versión nueva, la mayor versión publicada que se ha visto y, si la última consulta falló, cuándo, cuántas veces seguidas y un código del motivo (sin datos tuyos). Lo comparten las instancias que usan la misma carpeta. |
| `actualizaciones/` | La versión nueva descargada, con su fichero firmado, hasta que se instala, y cómo fue el último intento de cada copia de GodRemote. Entre «Actualizar y volver a abrir» y el arranque siguiente guarda también las pestañas que había. No se sincroniza ni entra en la copia de seguridad. |
| `novedades.json` | La versión más alta cuyas novedades ya has visto: por eso la pestaña sale una sola vez con cada versión. Es de este equipo: no se sincroniza ni entra en la copia de seguridad. |
| `ventanas.json` | Posición y tamaño de la última ventana suelta de cada equipo y tipo de pestaña. Es de este equipo: no se sincroniza ni entra en la copia de seguridad. |
| `ventana-principal.json` | Tamaño y sitio de la ventana principal, si estaba maximizada, el ancho del árbol y las carpetas plegadas. Es de este equipo: no se sincroniza ni entra en la copia de seguridad. (`ventana-principal.lock`, vacío, solo sirve para saber si ya hay otra ventana abierta.) |
| `felicitacion.json` | El último día que salió la felicitación de Navidad o de Año Nuevo (`ultima`) y si se ha pulsado «No volver a mostrar» (`no_volver`). Es de este equipo: no se sincroniza ni entra en la copia de seguridad. |
| `logs/` | Registros de las sesiones de terminal y grabaciones `.cast`. |
| `command_history.json` | Historial de órdenes por equipo. No entra en la copia de seguridad. |
| `edit/` | Copias temporales de los ficheros remotos abiertos con el editor de este equipo (**📝 Editar**). Las que se cierran con cambios sin subir se quedan aquí hasta que las borres. Solo para tu usuario. |
| `macros.json` | Snippets y sus atajos. |
| `tunnels.json` | Túneles del gestor de túneles, con cuál es el favorito de la barra de estado (`favorito`). |
| `navegador/` | Un perfil del navegador tunelizado por equipo (`navegador/<id>/`), creado solo para tu usuario. Guarda las cookies y las sesiones de ese servidor. No se sincroniza ni entra en la copia de seguridad; se borra desde los ajustes o desde la ficha del equipo. El de una conexión temporal va en `navegador/temporal-<id>/`, con un `.lock` vacío al lado mientras se usa, y se borra solo. |
| `sync.json` | Carpeta, intervalo y nombre de este equipo para la sincronización. |
| `sync-estado.json` | Lo último acordado con la carpeta de sincronización (base de la fusión) y los conflictos pendientes. |
| `antes-de-sincronizar-*.json` | Copias previas a aplicar cambios sincronizados (las 10 últimas). |
| `shares.json` | Carpetas que publico y que sigo, con la última copia de estas. |
| `tls_known_hosts.json` | Huellas de los certificados RDP y FTPS aceptados. |
| `rdp/` | Registros de la última ejecución del cliente RDP externo. Los de una conexión temporal se borran al cerrarse el cliente. |
| `vigilados.json` | Ficheros del servidor que se vigilan: equipo, ruta, cada cuánto se mira, cómo avisar y lo último que se vio de cada uno (fecha, tamaño y suma). Se guarda solo para tu usuario. No se sincroniza ni viaja en las carpetas compartidas, porque es de este equipo. |
| `vigilados/` | La última copia conocida de cada fichero vigilado (hasta 4 MB), para poder enseñar qué cambió. Solo para tu usuario; no se sincroniza ni entra en la copia de seguridad. |
| `informes/` | Informes de las veces que GodRemote se cerró solo (fecha, versión, sistema y traza del fallo; las rutas personales se sustituyen). Los 10 últimos. No se sincroniza ni entra en la copia de seguridad, y no se envía a ninguna parte. `vistos.json` guarda cuál fue el último que viste. |

**Si un fichero de datos está dañado** (o es de una versión más nueva y no se
entiende), GodRemote abre sin él y lo dice una vez, con su nombre. No lo toca
hasta que hay algo que guardar: entonces lo aparta como
`<nombre>.danado-<fecha>-<hora>.json` (por ejemplo,
`sessions.danado-20261224-134630.json`), sin pisar otra copia, y escribe el
nuevo. Si no puede apartarlo, no escribe encima. Si solo falla algún elemento,
carga los demás y hace lo mismo. Un `vault.json` que no se entiende nunca se
sustituye por otro.

Las claves de los servidores SSH no están aquí, sino en `~/.ssh/known_hosts`,
que se comparte con el `ssh` del sistema (`known_hosts.old` es la copia de
antes de la última sustitución).

Si se olvida la contraseña maestra, los secretos del baúl no se pueden
recuperar; el resto de la configuración sigue intacta.

## Seguridad

- **Lo único que GodRemote conecta sin que se le pida** es para mantenerse al
  día, y siempre con GitHub. Como mucho una vez al día (al arrancar o con el
  programa abierto; si falla, se reintenta a los 15 minutos, a la hora y luego
  cada 6 horas) hace una petición HTTPS a `github.com`, sin cuerpo ni datos
  del usuario, y lee de la respuesta el número de la última versión publicada.
  Si es más nueva, la descarga de `github.com` y `githubusercontent.com` y la
  instala cuando cierras GodRemote. Todo sale por el proxy de salida, si lo
  hay.
  - Nada de lo descargado se usa sin comprobar la firma (Ed25519) de quien
    publica GodRemote con la clave pública que lleva dentro el ejecutable. La
    firma cubre la versión, el tamaño y la suma SHA-256 de cada paquete, y se
    mira otra vez justo antes de instalar: controlar la red, un certificado o
    la página de descargas no basta para colar un programa. Tampoco se acepta
    una versión igual o anterior a la que tienes.
  - El certificado del servidor se comprueba con las autoridades de Mozilla
    que trae el programa y con las del sistema (para funcionar tras un proxy
    de empresa que inspecciona HTTPS); solo la consulta y la descarga de
    versiones usan las del sistema.
  - El aviso y la descarga se apagan por separado en **⚙ Ajustes → General →
    Actualizaciones**. La edición «SSH reforzada» no lleva nada de esto: no
    incluye TLS y no hace ninguna conexión por su cuenta.
- **Telnet, VNC y FTP sin cifrar no cifran nada**: úsalos solo en redes de
  confianza o a través de un túnel SSH.
- **Teclear la contraseña** de un equipo solo ocurre al elegirlo en el menú,
  nunca solo. No se enseña, no sale en ningún registro ni traza y se borra de
  la memoria al acabar. Va a donde esté el cursor en el equipo remoto: mira
  antes que sea el campo de la contraseña. Por VNC viaja sin cifrar, como todo
  lo demás.
- **FTP**: con «Sin cifrar», la contraseña y los ficheros viajan en claro;
  antes de enviar la contraseña se avisa (salvo con «No volver a avisar para
  este equipo» o con «Anónimo»). Con FTPS explícito, si el servidor no admite
  TLS no se sigue en claro. El certificado se comprueba con las autoridades
  de Mozilla que trae el programa; si no pasa, se pregunta con su huella, y si
  cambia se para la conexión y se pregunta con las dos. Los canales de datos
  deben presentar el mismo certificado que el de control. De la respuesta a
  `PASV` solo se usa el puerto: el canal de datos nunca va a una dirección que
  diga el servidor. Un nombre con saltos de línea no puede colar otra orden.
- **Algoritmos SSH antiguos**: de fábrica no se usan. Con un equipo que los
  tenga permitidos se ofrecen los últimos, y mientras se usen la pestaña lo
  avisa. Alguien con medios que esté en la red podría descifrar esa conexión o
  hacerse pasar por el equipo: permítelos solo donde no haya otra cosa.
- Con el cliente RDP externo la contraseña se entrega por la entrada estándar
  (FreeRDP 2 y 3), nunca en la línea de órdenes.
- Los túneles dinámicos y locales escuchan en `127.0.0.1` salvo que se indique
  otra dirección.
- El reenvío X11 da a las aplicaciones remotas acceso al servidor X (pueden
  leer el teclado y la pantalla de las demás aplicaciones X): actívalo solo
  con servidores de confianza. Con el servidor integrado ese acceso se queda
  entre las aplicaciones X de esa misma pestaña (también cuando salen en
  ventanas sueltas): no alcanza al resto de tu escritorio.
- **Reenvío del agente**: mientras dure la sesión, quien administre el
  equipo remoto puede usar tus claves a través del agente (no copiarlas).
  Actívalo solo en equipos de confianza. Los canales de agente que abra un
  servidor al que no se le pidió el reenvío se rechazan.
- **Proxy de salida**: el proxy ve a qué equipos y puertos te conectas (no
  el contenido, que va cifrado en SSH, RDP y FTPS; en Telnet, VNC y FTP sin
  cifrar sí lo vería).
  Con un proxy HTTP el usuario y la contraseña viajan sin cifrar hasta él.
- **Navegador tunelizado**: su proxy SOCKS5 escucha solo en `127.0.0.1`, en
  un puerto al azar y únicamente mientras el navegador está abierto.
  Chromium no admite usuario y contraseña en SOCKS5, así que mientras tanto
  cualquier programa de tu propio equipo que acierte el puerto podría usar
  el túnel: es el mismo riesgo que un `ssh -D` a mano. El perfil de cada
  equipo vive en la carpeta de datos de GodRemote, creada solo para tu
  usuario (permisos `0700` en Linux y macOS), y guarda las cookies y las
  sesiones de ese servidor; se puede borrar. El perfil propio no es un
  adorno: sin él, un navegador ya abierto se quedaría solo con la dirección
  y descartaría el proxy, y el tráfico saldría fuera del túnel. No se pasa
  `--disable-web-security`, ni `--ignore-certificate-errors`, ni
  `--remote-debugging-port`. La página de inicio de un equipo no viaja en
  las carpetas compartidas: se borra al publicar y al recibir, porque haría
  que GodRemote abriera una dirección puesta por otro.
- El servidor X integrado solo atiende las conexiones que llegan por un
  reenvío SSH y presentan la cookie de esa sesión. Si activas «Aceptar
  también programas de este equipo», escucha además en `127.0.0.1` **sin
  autenticación**: cualquier programa de tu equipo puede conectarse.
- Los enlaces del terminal los escribe el servidor: solo se abren los que
  empiezan por `http`, `https` o `ftp`, y se entregan al navegador sin pasar
  por un intérprete de órdenes. Una dirección escrita tal cual es la que se
  abre. En los enlaces con texto propio (OSC 8) el texto lo elige el servidor:
  al pasar el ratón se ve la dirección real y, si el texto parece otra
  dirección, o la dirección lleva un usuario delante del equipo, se pregunta
  antes de abrirla.
- **Portapapeles desde el servidor (OSC 52)**: el servidor puede escribir en
  el portapapeles, nunca leerlo: las peticiones de lectura no se contestan.
  Más de 1 MiB se descarta, y la reproducción de una grabación no copia nada.
  Lo que copia el servidor es lo que pegarás después: con servidores en los
  que no confíes, elige «Preguntar» o «No permitir».
- **Imágenes en el terminal**: lo que llega del servidor se acota antes de
  reservar memoria (tamaño de cada secuencia, píxeles y dimensiones que
  anuncian las cabeceras, descompresión, número de imágenes y memoria por
  terminal) y se decodifica fuera del hilo de la interfaz. El servidor nunca
  puede hacer que GodRemote lea un fichero o memoria de este equipo (el
  protocolo de kitty lo permite y se rechaza) ni que guarde nada en disco
  (un fichero de iTerm2 para descargar se ignora).
- Un túnel del gestor marcado para iniciarse solo abre una conexión SSH cada
  vez que arrancas GodRemote: márcalo solo en equipos de confianza.
- **Segundo factor (TOTP)**: el secreto se guarda cifrado en el baúl, nunca
  en claro, y un mismo código no se envía dos veces.
- **Disparadores que envían texto**: contestan a cualquier servidor o
  programa que escriba ese texto. No pongas contraseñas en ellos: se guardan
  sin cifrar en `settings.json`.
- **Registros, grabaciones e historial de órdenes**: guardan lo que se vio
  en pantalla, incluidos los secretos escritos a la vista (`mysql -pclave`).
  En Linux y macOS se crean legibles solo por el usuario (permisos 0600).
- El historial de órdenes se lee de la pantalla, que la escribe el servidor:
  por eso lo normal es escribir la orden en el terminal sin ejecutarla.
- Un `.cast` ajeno es entrada no fiable: al abrirlo se acotan su tamaño, sus
  dimensiones y sus tiempos, y lo que pregunte al terminal no se contesta.
- **Sincronización y carpetas compartidas**: lo que llega de la carpeta de
  sincronización o de un fichero compartido se trata como entrada no fiable
  aunque descifre: límites de tamaño, de elementos y de profundidad, costes
  de derivación de clave acotados, y solo se escriben los ficheros de
  configuración de siempre.
- De una carpeta compartida no se acepta nada que haga actuar a GodRemote
  por cuenta de otro (órdenes al conectar, túneles, reenvíos, la opción de
  tmux, la referencia a KeePass, a Bitwarden o a una credencial del baúl,
  «No volver a avisar» del FTP sin cifrar, definiciones de inventario) ni que
  rebaje la seguridad de tus conexiones (el permiso para los algoritmos SSH
  antiguos), ni saltos de línea en textos de una línea. Los identificadores de
  sus equipos se derivan: quien publica no puede hacerlos coincidir con los de
  tus equipos para llevarse sus credenciales. Una contraseña guardada es
  siempre de un equipo, nunca de la carpeta, y un fichero más antiguo que el
  último visto no se acepta.
- Quien tenga la contraseña de una carpeta compartida y pueda escribir en
  su ruta puede sustituir lo publicado: dásela solo a quien deba publicar o
  leer.
- `sync-estado.json`, `shares.json` y las copias previas guardan
  configuración en claro (como `sessions.json`), con permisos privados; el
  baúl va siempre cifrado dentro.
- **Enlaces `ssh://` y línea de órdenes**: un enlace se trata como entrada
  hostil y nunca se ejecuta nada de lo que traiga. El equipo solo puede ser
  un nombre ASCII o una dirección IP: nada que empiece por «-», ni espacios,
  ni caracteres invisibles o de control. El sistema pasa los enlaces como
  `--enlace URL`, y detrás de esa marca solo se admite un argumento: así unas
  comillas metidas en la dirección no pueden colar `--abrir …` y saltarse la
  confirmación. El canal entre ventanas es local y solo del usuario (socket
  0600, o tubería que no admite clientes remotos), y quien recibe vuelve a
  analizar los argumentos como si fueran suyos.
- **tmux**: los nombres de sesión que llegan del servidor se comprueban con
  una lista blanca (letras sin acentos, cifras, `_`, `-`, `.`, como mucho 64
  caracteres). Los que no pasan se enseñan saneados y no se pueden elegir, y
  nada sin comprobar entra en una orden.
- **Contenedores**: lo que contesta el servidor nunca entra tal cual en una
  orden. Las acciones van por el identificador hexadecimal del contenedor,
  los nombres de Kubernetes deben cumplir sus reglas, cada argumento va
  entrecomillado y se rechaza si lleva `$`, comillas, barras o caracteres de
  control; lo que no pasa se enseña saneado y «(sin acciones)». Las listas
  y la salida se acotan y cada orden tiene su tiempo máximo. Solo se
  pregunta al equipo al que ya se accede: no se buscan contenedores por la
  red. «Usar sudo» ni se publica ni se acepta en las carpetas compartidas.
- **Carpetas de inventario**: del inventario nunca se ejecuta nada. Las
  órdenes que se lanzan son siempre las mismas, con las opciones como
  argumentos sueltos. Lo que devuelven se acota: textos de una línea,
  direcciones solo con caracteres de dirección, como mucho 5000 equipos,
  32 MiB de salida y 2 minutos por orden. Solo se saca un salto si
  `ansible_ssh_common_args` es exactamente `-o ProxyJump=equipo` o
  `-J equipo` y ese equipo está en el inventario.
- **KeePass**: GodRemote solo lee la base, nunca la escribe. El fichero se
  acota (64 MiB) y una base que pida un coste de derivación de clave
  desmedido no se abre. La contraseña maestra se recuerda en memoria
  mientras GodRemote siga abierto y el baúl no se bloquee; solo se guarda en
  el baúl si se pide.
- **Bitwarden**: GodRemote solo lee, con la herramienta oficial `bw`, y no
  usa `bw serve` (abre una API local sin autenticación). La contraseña
  maestra nunca se guarda: va a `bw unlock` en una variable de entorno que
  solo tiene ese proceso, nunca en la línea de órdenes ni en disco. La llave
  de sesión que devuelve vive en la memoria de GodRemote (se pone a cero al
  soltarla) y viaja a las llamadas siguientes en `BW_SESSION`, solo en el
  entorno del proceso hijo. Bitwarden se vuelve a bloquear (`bw lock`) con el
  baúl de GodRemote, por inactividad y al cerrar. Lo que contesta `bw` se
  acota como entrada no fiable (tamaño, anidamiento, longitud de los textos).
  Las copias que quedan en memoria sin borrar, en «Limitaciones conocidas».
- **Desbloquear el baúl con este equipo** cede seguridad a cambio de
  comodidad: quien pueda usar tu sesión de este equipo podrá abrir el baúl.
  En Linux lo protege el llavero del escritorio; en Windows, Windows Hello
  es solo una puerta, y un programa que se ejecute con tu cuenta podría
  descifrar lo guardado con DPAPI. Viene desactivado y es de cada máquina.
- **Ficheros por el portapapeles del RDP**: los nombres que llegan del
  servidor se sanean (sin rutas ni «..», sin caracteres que no valgan en
  Windows, sin nombres reservados como `CON` o `NUL`, longitud acotada,
  duplicados renombrados). El número de entradas y el tamaño están acotados,
  nunca se escriben más datos de los anunciados, nada sale de la carpeta
  elegida (no se siguen enlaces) y nada se sobrescribe sin preguntar.
- **Copiar entre servidores** (SFTP y FTP): los nombres que llegan del origen
  no pueden salir de la carpeta de destino (`..`, barras invertidas, nombres
  que no son UTF-8), y en el destino no se escribe a través de enlaces
  simbólicos.
- **Credenciales guardadas del baúl**: el nombre, el usuario y la contraseña
  van cifrados en el baúl; la ficha del equipo solo guarda el identificador.
  Las carpetas compartidas nunca llevan esa referencia, ni al publicar ni al
  recibir: quien publica no puede hacer que tus equipos usen una credencial
  tuya con otro servidor. Reutilizar la contraseña de otro equipo nunca la
  enseña, y convertirla en credencial borra la copia propia solo después de
  guardar el árbol que apunta a la credencial.
- **Barra del servidor por equipo**: las rutas de disco van dentro de una
  orden que se ejecuta en el servidor, así que las de cada equipo o carpeta
  se validan (solo rutas absolutas con caracteres inofensivos) al escribirlas,
  al cargar, al sincronizar y al publicar o recibir una carpeta compartida.
- **Paneles de detalle de la barra de información**: las órdenes que se
  lanzan en el servidor son siempre las mismas, sin `sudo` y con la salida
  acotada, y solo mientras el panel está abierto. Lo que devuelven se trata
  como entrada no fiable: se recortan las listas y los textos, se quitan los
  caracteres de control y los que invierten la escritura, y se descartan los
  números imposibles (negativos, infinitos, contadores que retroceden).
- **Comprobaciones programadas**: son órdenes tuyas que se ejecutan solas,
  cada cierto tiempo, en todos los equipos de la carpeta elegida. Viajan con
  la sincronización, pero nunca se publican ni se aceptan por las carpetas
  compartidas.
- **Diagnóstico de conexión**: el informe nunca lleva contraseñas, claves,
  passphrases, códigos ni nada del baúl. «Ocultar nombres y direcciones»
  viene marcada, pero es heurística (véase «Limitaciones conocidas»): repasa
  el informe antes de compartirlo. Sin «Probar también la autenticación» no
  se envía ninguna credencial, solo el usuario. Solo se prueban la dirección
  y el puerto del equipo y de sus saltos: no recorre puertos ni redes.

## Limitaciones conocidas

- **RDP integrado**: probado de extremo a extremo contra el servidor
  «shadow» de FreeRDP 3: NLA y solo TLS, certificado, contraseñas, ratón y
  teclado, a través de un salto SSH y la negociación del sonido. El cambio de
  tamaño en caliente, los ficheros por el portapapeles y la decodificación
  del sonido están probados además contra servidores sintéticos (los
  extremos servidor de IronRDP), porque el «shadow» no cambia de tamaño, no
  tiene portapapeles y no emite sonido. Contra Windows (el Escritorio remoto
  del Windows Server del CI), una prueba automática cubre NLA, certificado,
  escritorio, ratón y teclado, contraseña incorrecta, cambio de tamaño en
  caliente, una sesión con sonido y cierre limpio; como comprobaciones extra,
  que solo avisan si fallan, prueba además el portapapeles de texto, el texto
  no ASCII, los ficheros en los dos sentidos (con cinco rondas de subida: de
  0 B a 20 MiB, con eñes y espacios, hasta veinte ficheros seguidos), que
  llegue el sonido, el teclado español, **Teclear** con tildes, ñ y € y que
  Ctrl+Alt+Supr abra la pantalla de seguridad. Sin probar contra xrdp ni GNOME
  Remote Desktop. Autenticación de red (NLA) con NTLM, sin Kerberos. Sin RD
  Gateway, redirección de granjas ni tarjetas inteligentes; sin micrófono,
  discos, impresoras ni varios monitores. Ficheros: hasta 10 000 entradas y 1
  TiB por copia; los de más de 2 GiB solo si el servidor admite ficheros
  grandes; no se ofrecen rutas de más de 259 caracteres ni enlaces de dentro
  de las carpetas. Lo copiado en el remoto no se puede pegar directamente en
  una aplicación de este equipo: se guarda con el botón. Sonido: por el canal
  estático RDPSND o por los canales dinámicos de audio (sin UDP), en PCM,
  G.711 o ADPCM, con unos 120 ms de retraso; en Windows Server la redirección
  del sonido viene prohibida de fábrica y hay que permitirla en el servidor;
  en Linux, la edición completa necesita la librería ALSA (`libasound2`). Si
  algo falla, la misma sesión se puede abrir con el cliente externo (clic
  derecho → «Abrir con el cliente externo»). La primera ejecución contra
  Windows enseñó que Windows pierde pulsaciones si le llegan muchas de golpe
  (el texto que se envía de una vez va ahora a unos 650 caracteres por
  segundo), que `Ctrl+V` podía pegar lo anterior y que, tras cambiar el
  tamaño, convenía pedir que se repinte el escritorio entero. Las tres cosas
  están corregidas, y con ellas la prueba del CI verifica también contra
  Windows el texto no ASCII, ráfagas de teclado, el portapapeles en los dos
  sentidos, los ficheros en los dos sentidos, el repintado completo tras
  cambiar de tamaño y el sonido (un tono que llega y se decodifica).
- **Teclado del RDP integrado**:
  - Las tablas se han escrito a partir de las distribuciones de Windows.
    Ante la duda, un signo va como Unicode.
  - Solo la española se ha probado de punta a punta (contra la pantalla X
    del servidor «shadow»); contra Windows la comprueba la prueba del CI
    como extra. Las demás, solo con pruebas unitarias.
  - El remoto debe usar la distribución anunciada. Si su sesión tiene otra,
    los signos salen cambiados; se arregla eligiéndola en la ficha del
    equipo.
  - Lo que va como Unicode no lo inyectan los servidores que no lo admiten
    (xrdp antiguos).
  - La detección en macOS, GNOME, KDE y Wayland no se ha probado en marcha,
    solo sus analizadores. El cliente externo usa su propia distribución.
  - El `Ctrl+V` sin texto local se reconoce al soltar la V: si se suelta
    antes Ctrl, se pierde.
  - `Ctrl+Alt+Fin` solo tiene prueba unitaria: no se ha probado en una
    sesión real.
- **Ficheros del RDP integrado**: lo copiado en el explorador de ficheros de
  este equipo no se pega con `Ctrl+V` en el remoto: hay que usar el botón o
  soltarlo sobre la pestaña.
- **Versión de la librería SSH**: la edición completa usa russh 0.65.1 en
  lugar de 0.65.4 (véase «Dos ediciones»); la edición «SSH reforzada» usa la
  0.65.4 y no trae RDP integrado.
- **Importación**: los formatos de PuTTY y MobaXterm se han programado a
  partir de su documentación y se han probado con ficheros de ejemplo
  escritos a mano, no con exportaciones reales. De MobaXterm no se importan
  las pasarelas SSH (se avisa para añadirlas como saltos) ni los tipos que
  GodRemote no tiene. Los `Include` y `Match` de OpenSSH no se siguen.
- **Carpetas con valores**: cambiar una carpeta no afecta a las pestañas ya
  abiertas, solo a las conexiones nuevas (salvo el color, que cambia al
  momento, y el permiso para los algoritmos SSH antiguos, que vale al
  reconectar).
- **Árbol: arrastrar, colores y marcas**:
  - Solo se arrastra en el árbol completo, de uno en uno. Desde Favoritos,
    Recientes, vistas guardadas o resultados de búsqueda no se arrastra; ahí
    sigue **Mover a**.
  - Soltar no se puede deshacer, igual que «Mover a».
  - **Color** no sale en el menú de las carpetas compartidas ni en lo que
    genera una carpeta de inventario. La propia carpeta de inventario cambia
    su color desde **✏ Editar carpeta…**.
  - En las fichas, la casilla del color sigue diciendo «pestaña» («Color
    propio para su pestaña»), aunque ahora también colorea el árbol.
  - Si un salto ya no existe o los saltos forman un bucle, la marca sigue y
    el texto emergente lo avisa con ⚠.
  - Las marcas solo salen en el árbol: ni en la paleta de órdenes ni en las
    pestañas.
  - Sin probar a mano: carpetas compartidas reales (usa las mismas
    comprobaciones que «Mover a»).
- **Etiquetas, favoritos y vistas**:
  - Las etiquetas de un equipo se sincronizan como un solo campo: si dos
    equipos tuyos le ponen etiquetas distintas a la vez, es un conflicto que
    enseña las dos listas y gana entera la que elijas; no se unen.
  - `#etiqueta` exige la etiqueta entera (no un trozo). No hay operadores O
    ni NO.
  - Las etiquetas van sin espacios: como mucho 16 por equipo o carpeta, de
    40 caracteres.
  - Las vistas se ordenan alfabéticamente, sin orden manual, y caben como
    mucho 200.
  - En «Ejecutar una orden» y en el panel de estado abiertos sobre una vista,
    elegir una carpeta en el desplegable deja la vista. Las vistas no
    aparecen en ese desplegable: hay que volver a abrir la ventana desde el
    menú de la vista.
  - Los favoritos de equipos de una carpeta compartida que sigues se
    conservan al llegar versiones nuevas, pero no se sincronizan con tus
    otros equipos, porque esas carpetas no se sincronizan.
  - Si cambias el favorito desde el menú con la ficha de ese equipo abierta,
    al guardar la ficha manda lo que diga la ficha.
  - «Guardar como equipo» desde una conexión rápida reciente no sustituye esa
    entrada de recientes por el equipo nuevo.
  - La copia propia de un equipo compartido lleva ya resueltas las etiquetas
    que heredaba de la carpeta.
- **Carpetas de inventario**:
  - Las nubes y Proxmox no se han probado contra cuentas ni clústeres
    reales, solo con el JSON documentado de sus herramientas.
  - La sesión de la nube (`aws sso login`, `az login`, `gcloud auth login`)
    la inicia el usuario en un terminal; GodRemote ni la inicia ni la
    renueva.
  - Una carpeta por perfil o región, suscripción o proyecto. No se agrupa por
    zona ni por grupo de recursos: va en las notas (**📃 Ver notas**).
  - Sin usuario en la carpeta ni en el inventario, los equipos de la nube no
    tienen usuario y la conexión falla al autenticar: hay que ponerlo en
    «Usuario». El `adminUsername` de Azure solo aparece en las notas.
  - Ansible sin `ansible-inventory` no lee `group_vars` ni `host_vars`, no
    evalúa Jinja (un `ansible_host` con plantilla deja fuera el equipo), no
    descifra Vault, no importa contraseñas y solo entiende saltos en la forma
    estricta descrita en «Seguridad».
  - En Windows no hay `ansible-inventory`; los ficheros INI y YAML sí se
    leen. Si una orden supera el tiempo máximo, un proceso que ella haya
    lanzado a su vez puede seguir vivo.
  - Los favoritos de los equipos generados son de cada equipo tuyo (no
    viajan).
  - Proxmox pregunta la dirección a como mucho 200 máquinas, de 4 en 4. La
    orden de cada máquina lleva su nodo y su número, sacados de la respuesta
    del propio nodo y comprobados antes (letras, cifras, puntos y guiones; un
    número). Las actualizaciones automáticas nunca piden contraseña ni
    aceptan una clave de servidor nueva: hace falta «Actualizar ahora» la
    primera vez. Si la clave ha cambiado, tampoco «Actualizar ahora» pregunta:
    hay que conectarse a ese nodo.
- **Barra de título integrada**:
  - En Windows 11 no aparece el menú de diseños de ajuste al pasar el ratón
    sobre maximizar, y el menú de ventana del sistema (Alt+Espacio) puede no
    estar.
  - En Linux depende de que el gestor de ventanas permita mover y
    redimensionar a petición de la aplicación (`_NET_WM_MOVERESIZE`); solo se
    ha probado con openbox, y no en Wayland.
  - En macOS no se ofrece.
  - En Windows no se ha visto funcionar: la sombra, maximizar sin la barra
    del sistema y el doble clic solo se han compilado.
- **La ventana, como la dejaste**: en Linux con X11, maximizada se ve un
  instante a su tamaño normal. En Wayland no se ha visto funcionar. No se
  recuerda la pantalla completa de macOS.
- **Tema claro**: el negro sobre los fondos de color del terminal (cabeceras
  y barra de htop) queda en unos 3,4:1; si esos colores se aclaran más,
  dejan de leerse como texto sobre el fondo.
- **Pestañas en ventanas propias**: cada ventana suelta se repinta junto con
  la principal, así que con muchas abiertas todo va algo más despacio. Una
  pestaña suelta no se renombra ni se duplica (hay que devolverla antes).
  Las preguntas que no son de la pestaña (ficheros sin guardar, avisos de
  enlaces, diagnóstico) salen en la principal, que se trae al frente. En
  Wayland el sistema coloca las ventanas a su manera y solo se recuerda su
  tamaño. Solo se ha probado en Linux con X11.
- **Terminal más estrecho**: cuando un terminal se queda con menos columnas
  (la ventana más pequeña, la letra más grande, el mosaico), se corta el final
  de las líneas ya escritas, y no vuelve al ensancharlo.
- **Menú de la barra superior**: las otras shells de la flecha de «Terminal
  local» y las últimas grabaciones de «Herramientas» no tienen orden en la
  paleta: si se ocultan esos menús, hay que volver a mostrarlos. Hasta 4
  niveles de grupos, 256 elementos y nombres de 40 caracteres. Lo que añada
  una versión más nueva se conserva pero no se pinta. Mover sin arrastrar
  requiere el botón derecho.
- **Vista dividida**: solo terminales (no SFTP ni escritorios), 16 como
  máximo; en el mosaico cada terminal lleva una cabecera reducida.
- **Espacios de trabajo**:
  - Un espacio guarda lo mismo que se reabre al arrancar: sí, terminales,
    exploradores y ficheros que se siguen de equipos guardados, escritorios
    integrados y terminales locales (con la shell de los ajustes); no,
    contenedores, conexiones rápidas, temporales o de un enlace, el editor de
    ficheros remotos, las comparaciones, el servidor X ni las novedades de la
    versión; tampoco lo que había en pantalla ni otras ventanas. De cada
    explorador se guardan sus carpetas.
  - Solo cabe un panel de estado a la vez: el del espacio sustituye al que
    hubiera abierto.
  - «Cerrar lo abierto» cierra pestañas; los túneles ya en marcha y el panel
    siguen.
  - Añadido junto a otras pestañas, el mosaico pasa a ser el del espacio.
  - `godremote --espacio` al arrancar abre solo ese espacio: ni las pestañas
    de la última vez ni el de arranque.
  - «Abrir este espacio al arrancar» se sincroniza como «reabrir las
    pestañas», así que vale para todos tus equipos.
  - Los nombres no se repiten (sin distinguir mayúsculas ni acentos). Si la
    sincronización trae dos iguales, `--espacio` pide renombrar uno.
  - Sin probar: pestañas de escritorio remoto dentro de un espacio (van por el
    mismo camino que la restauración al arrancar) y el panel de estado de una
    vista guardada.
- **Reconexión automática**: en terminales y exploradores SFTP; en Telnet no
  se distingue un corte de un cierre normal y no se reintenta, y en FTP el
  corte no se nota hasta que se usa. De fábrica hace 6 intentos (unos 2
  minutos): tras una suspensión con una VPN lenta puede rendirse; se puede
  subir hasta 50 en **⚙ Ajustes → Conexiones**. Mientras una reconexión espera
  a que se desbloquee el baúl, la cabecera de la pestaña sigue diciendo
  «Reconectando en 1 s (intento N de M)».
- **Con GodRemote minimizado** siguen la reconexión, los túneles, las copias
  programadas, los ficheros vigilados, los avisos del escritorio y el bloqueo
  del baúl. Una vez bloqueado, lo que necesite una contraseña guardada no
  puede continuar hasta que se abra. Se ha probado minimizando la ventana en
  Linux con X11; en Windows, macOS y Wayland, no.
- **Keepalive**:
  - Con «0 sin respuesta», una conexión muerta solo se nota al escribir o
    cuando TCP se rinde, que puede tardar minutos.
  - Si la red se cae en medio de un envío muy grande (por ejemplo, un pegado
    enorme), el keepalive de SSH puede quedar retenido hasta que TCP se
    rinda.
  - En Windows anteriores a 10 (1703) no se fija el número de pruebas del
    keepalive de TCP: queda el del sistema. El keepalive de TCP en Windows y
    macOS solo se ha compilado.
  - Sin probar: servidores que de verdad no contestan al keepalive y una
    suspensión real del equipo.
- **Algoritmos SSH antiguos**: la librería SSH no tiene claves de servidor DSA
  (`ssh-dss`), cifrados arcfour y blowfish ni integridades `hmac-md5` y
  `hmac-sha1-96`: si un equipo solo habla eso, el mensaje dice que no hay nada
  en común. Tampoco vale un group-exchange de menos de 2048 bits ni una clave
  RSA de servidor de menos de 1024. Lo permitido solo en una pestaña no vale
  para lo que se conecta por su cuenta (ficheros vigilados, copias
  programadas). Se ha probado con OpenSSH 9.6 configurado solo con lo viejo,
  no con un switch ni un router de verdad.
- **tmux**:
  - Hace falta tmux y una shell POSIX (`sh`) en el servidor. En equipos sin
    ella (Windows, equipos de red) se abre la shell normal.
  - Los nombres de sesión que escribas solo admiten letras sin acentos,
    cifras, `_` y `-`; los puntos y los dos puntos se cambian por `_`, como
    hace el propio tmux. Las sesiones del servidor con otros caracteres
    (espacios, acentos…) se ven, pero no se pueden elegir.
  - Si cambias de sesión desde dentro de tmux (prefijo + s), GodRemote no se
    entera: al reconectar vuelve a la última elegida con él.
  - Dentro de tmux la pantalla es de tmux. El historial de GodRemote, la
    búsqueda en el historial, el historial de órdenes, el aviso de fin de
    orden y «Seguir al terminal» pueden no ver lo que pasa dentro; el
    historial de tmux se recorre con su prefijo + [.
  - Las shells que ya estaban abiertas en la sesión conservan las variables
    de la primera conexión (`SSH_AUTH_SOCK`, `DISPLAY`), así que el agente y
    X11 reenviados pueden no llegarles tras reconectar. Es como funciona
    tmux.
  - Con **Preguntar**, si la consulta de sesiones no contesta a tiempo
    (5 s), se abre la shell normal. Con una sesión fija se intenta entrar
    igualmente.
  - «creada hace…» usa el reloj del servidor.
  - Probado solo contra OpenSSH 9.6 con tmux 3.4 en Linux; no con versiones
    antiguas de tmux ni con shells de inicio fish o csh.
- **Contenedores**:
  - Probado con Docker 29 y Podman 4.9 reales, en este equipo y por SSH (y
    Podman sin privilegios). Kubernetes solo con un `kubectl` simulado que
    contesta con el formato real: no se ha probado contra un clúster.
  - Hace falta una shell POSIX (`sh`) en el equipo: no vale para servidores
    Windows con OpenSSH.
  - Las herramientas se buscan en el `PATH` de una sesión SSH sin terminal,
    más `/usr/local/bin`, `/usr/local/sbin`, `/snap/bin` y
    `/opt/homebrew/bin`.
  - Kubernetes: siempre el contexto actual de `kubectl` y nunca con sudo;
    solo shell y registro de los contenedores normales de los pods (ni los
    de inicio ni los efímeros), sin acciones sobre los pods.
  - Docker y Podman: solo arrancar, parar y reiniciar; un contenedor en
    pausa no se reanuda desde la ventana.
  - En imágenes sin shell no se puede entrar. Las pestañas de contenedor no
    se reabren al arrancar; en ellas, «📂 SFTP» abre el SFTP del equipo, no
    el del contenedor.
  - Con «Usar sudo», `sudo` restablece el entorno: variables como
    `DOCKER_HOST` no llegan a docker.
- **Seguir al terminal**: depende de que la shell anuncie su carpeta; en
  `zsh`, `fish` o shells mínimas puede hacer falta configurarlo.
- **Edición remota con el editor de este equipo** (**📝 Editar**):
  - Para saber si el fichero ha cambiado en el servidor se miran su fecha y su
    tamaño; un cambio que deje los dos iguales no se nota. En FTP depende de
    lo que dé el servidor.
  - En Windows, los ficheros que se ejecutan con un doble clic (`.bat`, `.js`,
    `.ps1`, `.py`, `.sh`…) se abren con el Bloc de notas, para que un guion
    del servidor no se ejecute en tu ordenador. Si tienen asociado un editor
    conocido (VS Code, Notepad++…), con ese; y si has puesto uno en
    **⚙ Ajustes → Ficheros y registros**, siempre con él. En macOS, los que
    lanzan algo (`.command`, `.terminal`…) van al editor de texto. Solo está
    comprobado con pruebas automáticas.
- **Editor de ficheros remotos**:
  - Como mucho 4 MB por fichero y 20 000 bytes por línea. Las líneas de más
    de 4000 bytes se ven sin resaltar.
  - Solo UTF-8 (con o sin BOM). Latin-1 o UTF-16 se editan con **📝 Editar**.
  - El área de texto es propia: los lectores de pantalla no leen el texto, el
    método de entrada (IME) solo se ha probado con eventos simulados y no se
    puede arrastrar lo seleccionado.
  - Deshacer guarda como mucho 64 MB de cambios o 1000 pasos; lo más antiguo
    se olvida.
  - Buscar recorre el fichero entero cada vez que cambia lo buscado: con
    4 MB, unos 10–15 ms por letra.
  - No hay varios cursores, plegado, autocompletado ni ficheros locales.
  - El resaltado es aproximado, línea a línea: no reconoce los heredocs de
    shell ni los bloques `|` y `>` de YAML.
  - El cambio en el servidor se detecta por tamaño y fecha, con resolución
    de 1 s: un cambio del mismo tamaño en el mismo segundo de la carga no se
    nota.
  - Sustituir el fichero crea uno nuevo, así que se pierden los enlaces duros
    y, salvo como root desde el modo sudo, las ACL y los atributos extendidos.
    Si no se puede conservar el dueño (no somos ni root ni el dueño), se
    sobrescribe en el sitio y se avisa.
  - Un fichero borrado en el servidor y guardado con «Sobrescribir» se recrea
    con permisos 600.
  - El mismo fichero abierto por dos enlaces distintos ocupa dos pestañas.
  - El diálogo de «Guardar una copia en este equipo…» bloquea la ventana
    mientras está abierto, como el resto de diálogos de ficheros de la
    aplicación.
  - Sin probar a través de saltos (bastiones) ni con un servidor SFTP que no
    sea OpenSSH.
- **SFTP**: reanudar da por bueno lo que ya hay en el destino (no hay suma
  de comprobación). Las transferencias normales no conservan la fecha del
  fichero; la sincronización sí. La sincronización se detiene en el primer
  error, no sigue enlaces simbólicos ni ficheros especiales (los lista como
  «no se sincroniza») y aplica el mismo modo a ficheros y carpetas en el
  cambio de permisos recursivo. Arrastrar y soltar se ha probado en Linux
  (X11) con un origen sintético, no desde un explorador de archivos real ni
  en Windows, macOS o Wayland.
- **SFTP entre servidores, comparar y marcadores**:
  - La copia entre servidores pasa los datos por este equipo: va a la
    velocidad de la conexión más lenta de las dos. No hay copia directa
    entre los servidores.
  - No conserva la fecha ni los permisos del origen, como pasa con las
    subidas y descargas. No copia los enlaces simbólicos ni los ficheros
    especiales que haya dentro de una carpeta, ni los nombres que no son
    UTF-8 o que llevan barra invertida. En el destino no se escribe a través
    de enlaces: ese elemento da error.
  - Comparar y sincronizar son solo entre este equipo y el servidor de la
    derecha; no comparan dos servidores entre sí.
  - Lo que se suelta desde el explorador del sistema siempre sube al panel
    derecho.
  - El panel izquierdo abre su propia conexión aunque ese equipo ya tenga
    otra pestaña abierta, así que se vuelve a autenticar. La última carpeta de
    cada equipo se recuerda solo mientras GodRemote está abierto (las pestañas
    que se reabren sí vuelven a las suyas).
  - Ya no hay copia a «otra pestaña SFTP abierta»: se elige el equipo a la
    izquierda.
  - El panel izquierdo con FTP solo se ha probado de forma automática (no a
    mano), y a través de saltos o del proxy, con KeePass, Bitwarden o segundo
    factor, no se ha probado.
  - La suma del contenido necesita que el servidor deje ejecutar órdenes y
    tenga `sha256sum`; si no, se compara por tamaño y fecha y se avisa. Con
    un `sha256sum` sin `-z` (el de BusyBox, que no se ha probado), los
    nombres con salto de línea o barra invertida se quedan sin comprobar. Al
    cancelar, el `sha256sum` que esté en marcha en el servidor puede
    terminar ese fichero.
  - Los marcadores de un equipo compartido son los que publica su dueño. Los
    de una conexión rápida no se guardan.
  - Sin probar: un servidor Windows y la copia hacia un destino detrás de
    saltos (bastiones).
- **FTP**:
  - Sin modo activo (`PORT`/`EPRT`), sin enlaces `ftp://` para abrirlo desde
    fuera y sin `godremote ftp …`.
  - Las autoridades de certificación son las de Mozilla que trae el
    programa, no las del sistema: un certificado de una autoridad propia de
    la empresa se pregunta por huella la primera vez. No se comprueba la
    revocación de certificados.
  - Con `LIST` (servidores sin `MLSD`, como vsftpd) la fecha del listado es
    aproximada y se toma como UTC. Comparar y sincronizar piden la fecha
    exacta de cada fichero con `MDTM`: más lento con muchos ficheros.
  - Para fijar la fecha al sincronizar hace falta `MFMT` o `MDTM` con fecha
    (en vsftpd, `mdtm_write=YES`, que viene de fábrica). Si no, los ficheros
    subidos vuelven a salir distintos en la siguiente comparación.
  - Una línea de `LIST` con un formato raro no aparece. En el formato de
    Windows se pierden los espacios del principio del nombre.
  - Cancelar cierra esa conexión (no envía `ABOR`); se abre otra cuando hace
    falta.
  - Si un servidor exige reanudar TLS en los canales de datos y no se
    consigue, da el error 522. En vsftpd se quita con `require_ssl_reuse=NO`.
  - Una pestaña FTP no se entera de que se ha caído la red hasta que se usa:
    entonces conecta otra vez sin salir de la carpeta y, si no puede, da
    error.
  - Probado de forma automática contra vsftpd 3.0.5 y a mano contra
    pure-ftpd 1.0.50 (`MLSD`, `MLST`, `MFMT`, `SITE CHMOD` y reanudar). El
    formato de listado de Windows, solo con pruebas unitarias. Sin probar:
    ProFTPD, FileZilla Server, IIS, el proxy de salida, y KeePass o
    Bitwarden con FTP.
  - En la edición «SSH reforzada» no hay FTP: los equipos FTP se ven y se
    editan, pero no conectan.
- **Tipos de letra**: un tema que pide una fuente que no está instalada usa
  la integrada (y lo avisa en el editor).
- VNC: sin cifrado (VeNCrypt/TLS) ni las codificaciones Tight; el portapapeles
  solo admite texto Latin-1, como define el protocolo.
- Escritorios remotos: la tecla Windows y Ctrl+Alt+Supr solo desde los
  botones (en RDP, Ctrl+Alt+Supr también con Ctrl+Alt+Fin); Ctrl+Alt a la
  vez se trata como AltGr.
- **Teclear** no puede saber qué distribución usa el equipo remoto. En RDP, si
  su sesión usa otra que la anunciada, los signos cambian: elígela en la ficha
  del equipo; y lo que va como Unicode no llega a la consola de una máquina
  virtual abierta dentro del escritorio, que solo entiende teclas. En la
  consola VNC de una máquina virtual (QEMU, Proxmox) solo llega lo que tiene
  tecla en su teclado, el estadounidense de fábrica: ni ñ, ni €, ni tildes. En
  VNC no se puede quitar el Bloq Mayús del equipo remoto (en RDP se quita
  antes de empezar). Las contraseñas de KeePass y Bitwarden no se ofrecen.
- **Servidor X integrado**: protocolo básico de X11, BIG-REQUESTS, RENDER,
  SHAPE, RANDR (este solo informa: no cambia resoluciones), XKEYBOARD y
  XInput 2.0. Sin XFIXES, MIT-SHM, XTEST, Composite, DAMAGE, SYNC,
  Present/DRI3, XINERAMA ni GLX: no funciona lo que use OpenGL, y siguen sin
  probar Qt 6, Chromium/Electron, Firefox y LibreOffice; para ellas, el
  servidor X del sistema.
  - De XKB se sirve el teclado (mapa, nombres, controles, compatibilidad y
    estado), con un solo grupo; no hay geometría, indicadores ni
    `GetKbdByName`, y las peticiones que cambian el teclado se aceptan sin
    efecto.
  - De XInput solo hay la versión 2.0, con un puntero y un teclado: sin
    desplazamiento suave (la rueda llega como botones 4–7), pantallas
    táctiles, gestos, barreras, eventos «raw» ni propiedades de dispositivo;
    de XInput 1 solo hay la versión y la lista de dispositivos.
  - De RENDER faltan piezas poco usadas (los operadores «disjoint» y
    «conjoint» se tratan como los básicos, los filtros de convolución como
    «nearest», y no hay mapas de alfa).
  - No hay visual con transparencia (ARGB), así que no hay ventanas
    translúcidas, y los menús flotantes de GTK 4 salen con un margen negro
    donde iría su sombra.
  - GTK 4 sin `GSK_RENDERER=cairo` va lento y puede dejar zonas sin pintar
    al redimensionar; es cosa de Mesa cuando no hay MIT-SHM. De GTK 4 tienen
    prueba automática `zenity` y `gtk4-widget-factory`; `gtk4-demo` solo se
    ha visto a ojo.
  - En su pestaña trabaja en una sola pantalla, con un gestor de ventanas
    sencillo: mover, redimensionar, minimizar, maximizar, traer al frente y
    cerrar. La pantalla completa y el arrastre desde las barras propias de
    GTK están hechos pero sin probar con aplicaciones reales. Los cursores
    animados solo tienen prueba unitaria: no se han visto en pantalla.
  - Las ventanas sueltas son experimentales y vienen desactivadas. Solo
    están probadas en Linux con X11 (ni Windows, ni macOS, ni HiDPI, ni
    varios monitores): con prueba automática, `xterm`; a ojo, aplicaciones
    GTK 3 y GTK 4 y un diálogo de `yad`; no con Qt 5, Tk, Motif ni Java, ni
    sin gestor de ventanas, ni a través de una conexión SSH real. En Wayland
    no están disponibles: la vuelta a la pestaña está programada, pero no se
    ha visto en un Wayland real. Los diálogos no quedan ligados a su ventana
    y pueden quedar detrás. Minimizar o maximizar desde el marco del sistema
    no se le cuenta a la aplicación. Las ventanas con forma salen
    rectangulares. Con monitores a la izquierda o encima del principal
    (coordenadas negativas) el ratón no llega bien. Un píxel X equivale a un
    punto de la interfaz, así que con HiDPI o zoom saldrán escaladas. El
    arrastre desde las barras propias de GTK lo hace el sistema y tarda unos
    fotogramas en empezar, y el cursor de imagen se pinta por software
    dentro de la ventana.
  - El texto del protocolo básico se dibuja con dos fuentes integradas (una
    de ancho fijo y otra proporcional), sea cual sea la fuente X pedida, así
    que sus medidas no coinciden al píxel con las de un servidor X
    tradicional (las aplicaciones que traen sus propias letras por RENDER
    —GTK, Qt, `xterm -fa`— no lo notan).
  - En las aplicaciones Xlib clásicas (Tk, Motif) solo se ha probado el
    tecleo Latin-1: el «€» no llegó en la prueba, hecha sin configuración
    regional UTF-8.
  - Las selecciones grandes (más de 1 MB) no se transfieren.
  - `xdotool` encuentra e inspecciona ventanas, pero no puede teclear ni
    pulsar (falta XTEST).
  - Una aplicación hostil no puede tumbar GodRemote ni agotar su memoria,
    pero sí tener ocupado el servidor X un rato. El rendimiento solo se ha
    medido en local, no por una red real.
  - Nada de lo nuevo (cursores, minimizar, XKEYBOARD y XInput, ventanas
    sueltas) se ha probado en Windows ni en macOS.
- **Agente SSH y Pageant**: con Pageant (PuTTY), la autenticación, el
  listado de claves y el reenvío del agente están hechos y compilan para
  Windows, pero no se han ejecutado. El agente de OpenSSH, reenvío incluido,
  tampoco se ha probado en Windows. La «Ruta del agente SSH» se ha probado
  con un `ssh-agent` de OpenSSH escuchando en una ruta propia, no con los
  agentes de Bitwarden, 1Password ni KeePassXC.
- **Certificados SSH**: solo de usuario; los certificados de host siguen sin
  admitirse. Al importar de OpenSSH no se lee `CertificateFile`. Las
  carpetas no tienen campo de certificado: con la clave de la carpeta solo
  vale el `-cert.pub` que haya junto a ella. No se generan ni se firman
  certificados. Los certificados de llaves `-sk` no se han probado.
- **Segundo factor (TOTP)**: solo códigos por hora, no HOTP ni avisos push.
  El relleno depende del texto de la pregunta («verification code», «código
  de verificación», «OTP», «one-time», «token», «passcode»…); si el
  servidor pregunta de otra forma, se pide a mano. Hace falta que el reloj
  esté en hora. No hay lector de QR. Cualquier texto de letras es base32
  válido, así que un secreto mal copiado no siempre se detecta al
  escribirlo. Con periodos largos, si el código actual ya se usó y el
  siguiente tarda más de 45 s, se pide a mano. Un segundo paso que no sea
  contraseña o keyboard-interactive (dos claves, GSSAPI) falla con un
  mensaje que lo dice.
- **Llaves FIDO2**: solo a través del agente; GodRemote no habla con la
  llave (no genera claves `-sk` ni pide el PIN). Probado sin hardware: con
  una llave simulada en software y con `sk-dummy`, el proveedor de pruebas
  de OpenSSH; nunca con una llave física (toque real, PIN, llave
  desconectada).
- **Servidor que cambia de clave**:
  - Un `ssh` anterior a la 8.5, que comprueba también la dirección, puede
    avisar por ella si la línea llevaba nombre y dirección: ahí sigue la clave
    de antes.
  - Si cierras la ventana suelta de un SFTP, un FTP, un RDP o un VNC con la
    pregunta abierta, la pregunta pasa a la ventana principal. La de un
    terminal se cierra con él.
- **Proxy de salida**: HTTP `CONNECT` con autenticación básica y SOCKS5 sin
  autenticación o con usuario y contraseña; sin NTLM ni Kerberos, sin
  proxies encadenados y sin fichero de configuración automática (PAC). El
  cliente RDP externo no lo usa. En Telnet no hay «conexión directa» por
  equipo.
- **Diagnóstico de conexión**:
  - Los algoritmos acordados solo se conocen si el intercambio de claves
    termina; con una clave de host cambiada, no.
  - Sin probar la autenticación, si la clave del servidor es nueva se le
    envía el usuario (para saber qué métodos admite) aunque la clave no se
    haya verificado.
  - RDP abre tres conexiones cortas al mismo puerto. El certificado solo se
    comprueba con el cliente integrado. No se prueba la autenticación de RDP
    ni de VNC: no se envía ninguna contraseña.
  - Ocultar es heurístico: oculta lo que figura en las fichas, el proxy y la
    carpeta del usuario, y toda IP o ruta personal. Un nombre que solo
    aparezca en un mensaje de error del servidor puede quedar. En los
    mensajes de error, un equipo llamado como una palabra corriente
    («servidor») puede sustituir esa palabra.
  - El tiempo de un paso en el que se pregunta algo (contraseña, segundo
    factor) incluye lo que se tarde en contestar.
  - FTP: el canal de datos se prueba con `LIST` aunque el servidor tenga
    MLSD, y no se sube ni se baja nada. Si el servidor solo contesta a
    `FEAT` tras entrar, sin probar la autenticación no se ven sus funciones.
    Sin cifrar y sin «No volver a avisar», la autenticación no se prueba.
  - Sin probar: «Exportar informe…» a mano; el proxy de salida (también con
    FTP), Telnet y serie con un servidor o un dispositivo reales (solo con
    servidores falsos); KeePass y el segundo factor dentro del diagnóstico.
- **Ventana de ajustes**:
  - El buscador encuentra los apartados por sus títulos, casillas, botones
    y unas palabras clave, no por los textos de ayuda que salen al pasar el
    ratón. Enseña el apartado entero, y las secciones plegables (los atajos,
    el editor del menú) no se despliegan solas.
  - El tamaño de la ventana se recuerda mientras GodRemote está abierto, no
    entre arranques (la categoría elegida, sí).
  - `Ctrl+F` solo lleva al buscador con el foco en la ventana de ajustes; en
    un terminal sigue siendo del terminal.
- **Atajos de teclado**:
  - Los de la aplicación también los captura GodRemote en un escritorio
    remoto, que no los recibe.
  - Se sincronizan tal cual entre equipos: una combinación con Cmd (macOS)
    no sirve en Windows ni en Linux.
  - En Windows, `Ctrl+Insert` llega igual que `Ctrl+C`: sin nada
    seleccionado también interrumpe, y al capturarla en el editor queda como
    `Ctrl+C`.
  - `Ctrl+V` sin texto en el portapapeles (vacío o con una imagen) no hace
    nada en el terminal, aunque se haya quitado de «Pegar»: el sistema no da
    el evento.
  - El Ctrl derecho: egui no lo distingue en sus modificadores, así que se
    sigue cada pulsación de Ctrl. Si se entra en la ventana con el Ctrl
    derecho ya pulsado, cuenta como Ctrl normal hasta soltarlo.
  - No hay atajo para ir a una pestaña por su número.
  - Sin probar en Windows ni en macOS (solo el razonamiento sobre cómo los
    entrega egui y la compilación para Windows), ni en Wayland.
- **Selección en el terminal**:
  - Se suelta al redimensionar el terminal.
  - Lo que se reescribe dentro de una línea (una barra de progreso, el
    indicador) no suelta la selección: queda seleccionado lo que haya ahora
    en esas posiciones.
- **Tecla Opción (macOS)**: probada solo con pruebas automáticas (no hay un
  Mac en las pruebas a mano ni en el CI para esto).
  - Como Meta, las teclas muertas de Opción las sigue tratando el sistema, y
    Opción+Mayús+número envía Esc y el número, sin Mayús.
  - En un escritorio remoto, Opción con una tecla que no escribe (F4,
    flechas, Tab) lleva Alt, pero se suelta tras cada pulsación: un Alt+Tab
    repetido manteniendo Opción no queda pulsado entre teclas.
  - En el editor de snippets no se avisa de que un atajo Opción+tecla no
    actuará en macOS; solo en **⚙ Ajustes → Teclado y ratón**.
- **AltGr en Windows**: si Windows presenta AltGr como Ctrl+Alt (Ctrl y Alt
  pulsados de verdad, o una distribución en la que no se detecta AltGr), el
  sistema de ventanas no entrega el carácter y no se escribe nada.
- **Abrir desde fuera**:
  - En macOS los enlaces no llegan a GodRemote: el sistema los entrega con un
    evento (`application:openURLs:`) que winit 0.30 no pasa a la aplicación.
    La línea de órdenes sí funciona. Los esquemas quedan comentados en
    `Info.plist`, listos para activarse: declarados ya, el sistema abriría
    GodRemote sin la conexión.
  - En Windows (sin probar), si en Configuración (Aplicaciones, Aplicaciones
    predeterminadas) hay otro programa elegido para un esquema, Windows usa
    ese; GodRemote lo avisa en Ajustes, pero no puede cambiarlo. El
    ejecutable no tiene consola: `--help` y `--version` salen en un cuadro de
    diálogo, salvo que la salida se redirija (`godremote --version > v.txt`).
  - En Linux, el `xdg-open` genérico (sin escritorio) no entiende las
    comillas de `Exec=`: si la ruta del ejecutable tiene espacios o
    caracteres especiales, solo lo abrirán los escritorios (GNOME, KDE…).
    Algunos escritorios guardan la preferencia de programa en su propio
    sitio.
  - Una sola ventana: si la ruta del socket no cabe (unos 100 caracteres) ni
    hay `$XDG_RUNTIME_DIR`, cada invocación abre su propia ventana. Dos
    invocaciones simultáneas sin ninguna ventana abierta pueden abrir dos
    ventanas. Lo que llegue justo mientras la ventana se cierra se pierde.
  - Nombres de equipo solo en ASCII (los nombres con acentos, en su forma
    `xn--…`) e IPv6 sin zona (`%eth0`). De un enlace `rdp://` al estilo de
    Microsoft solo se toman el equipo, el puerto y el usuario. La
    coincidencia con equipos guardados compara el nombre tal cual: no
    resuelve alias ni distingue nombre de IP.
- **Pegar varias líneas**: la pregunta sale aunque la shell remota admita el
  pegado entre corchetes (que ya evita la ejecución inmediata).
- **Órdenes al conectar**: solo en SSH; se escriben en el terminal como si
  se teclearan, así que dependen de que la shell esté lista (se espera a que
  deje de saludar, o cuatro segundos).
- **Otra consola en el mismo equipo**:
  - Cada consola gasta una sesión de la conexión y su barra del servidor,
    otra: con el `MaxSessions 10` que trae OpenSSH, la sexta ya conecta de
    nuevo (y lo dice).
  - Al reabrir las pestañas (al arrancar, desde un espacio de trabajo o con
    `Ctrl+Mayús+Z`), cada una vuelve con su propia conexión y, si el equipo
    tiene túneles, las que no los llevan dicen que el puerto está en uso.
  - Tras un corte, los túneles los lleva la primera que vuelve: al cerrarla se
    cierran.
  - No enseña el saludo del servidor (motd, «Last login»). Si el perfil de la
    shell cambia de carpeta, gana él.
  - Si dentro del terminal se ha saltado a otro equipo con `ssh`, la nueva se
    abre en el de la pestaña.
  - En servidores Windows empieza en la carpeta de inicio. También en los que
    no tienen idioma puesto, si el nombre de la carpeta lleva mayúsculas
    acentuadas o Ñ.
- **Ejecutar en varios equipos**: sin terminal (como `ssh equipo 'orden'`),
  de modo que no sirve para órdenes que preguntan algo; guarda hasta 512 KB
  de salida por equipo; si se agota el tiempo o se cancela, la orden puede
  seguir ejecutándose en el servidor. Al agrupar, el diff por líneas se
  limita a 4 millones de celdas (por encima, la salida se enseña entera), y
  una salida recortada nunca se agrupa con una entera.
- **Panel de estado**:
  - Solo equipos SSH, y datos completos solo en Linux (`/proc`). Hace falta
    una shell POSIX y poder ejecutar órdenes; si no, el equipo figura «sin
    datos», con su latencia.
  - Una ventana (una carpeta) a la vez. Cambiar de carpeta o recargar
    reinicia conexiones, historial y gráficas, que solo viven en memoria.
    Los cambios del árbol y el tope de conexiones se aplican al recargar
    (🔄).
  - Cada equipo abre su propia conexión y las de sus saltos: N equipos tras
    el mismo bastión son N conexiones al bastión.
  - Con más equipos que conexiones permitidas, cada uno se actualiza solo
    cuando le toca y reconecta en cada turno.
  - Las credenciales tecleadas sin guardar en el baúl no se recuerdan: la
    siguiente reconexión deja el equipo en «falta credencial».
  - Los umbrales son comunes a todos los equipos, y la carga solo se juzga
    si se conoce el número de núcleos.
  - El disco más lleno descarta por tipo tmpfs, squashfs, overlay, FUSE de
    usuario y los de solo lectura, salvo la raíz.
  - La latencia es la de un sondeo SSH de extremo a extremo, no un ping.
  - Al cerrar, la consulta remota termina en su siguiente escritura, como
    mucho un intervalo después.
  - La ventana necesita unos 980 puntos de ancho.
  - Sin comprobar: Windows (solo se sabe que compila), servidores reales que
    no sean Linux o que lleven BusyBox (se han simulado), la contraseña como
    credencial (se probó con una passphrase, que usa la misma pregunta), el
    bloqueo del baúl por inactividad (se probó bloqueándolo desde la paleta),
    carpetas de cientos de equipos, sesiones de horas y, desde la interfaz,
    equipos tras un salto (sí en las pruebas automáticas).
- **Comprobaciones programadas**:
  - Un solo panel a la vez: abrir el de otra carpeta sustituye al que
    vigilaba en segundo plano.
  - En cada equipo las comprobaciones van de una en una; una lenta retrasa a
    las demás, hasta su tiempo máximo.
  - Se juzgan los primeros 64 KiB de la salida y se enseñan 2000 caracteres.
    El texto se busca literal, sin expresiones regulares.
  - En servidores sin shell POSIX la orden va tal cual: al agotar el tiempo
    solo se pide al servidor que la pare, y lo que lanzó puede quedarse en
    marcha. Con shell POSIX hacen falta `sh`, `dd` y `cat` en el servidor.
  - Un aviso pendiente de un equipo caído sigue activo en el historial hasta
    que, al volver, la comprobación pase.
  - Sin probar: el aviso de cambios llegados por sincronización con el panel
    abierto, servidores que no son OpenSSH o no tienen shell POSIX, y shells
    de entrada csh o fish.
- **Baúl**: el bloqueo por inactividad mira el teclado y el ratón dentro de
  GodRemote, no la sesión del sistema. En Linux y macOS el tiempo con el
  equipo suspendido no cuenta; en Windows, sí. Las sesiones ya abiertas
  siguen; una reconexión que necesite una contraseña guardada la pedirá (con
  una credencial guardada, pide antes desbloquear el baúl).
- **Credenciales guardadas del baúl**:
  - Una credencial tiene un solo secreto (contraseña o passphrase); el TOTP
    sigue siendo de cada equipo.
  - La barra de estado cuenta los secretos del baúl, y una credencial son 2 o
    3.
  - Si una credencial se borra en otro equipo sincronizado, la ficha muestra
    «(credencial borrada: elige otra)» y al conectar se pregunta.
  - Convertir la contraseña de otro equipo se hace al pulsar el botón, no al
    guardar la ficha: cancelar la ficha después no lo deshace (el equipo de
    origen sigue con la misma contraseña, ahora como credencial).
  - No se juntan solas las contraseñas iguales de equipos distintos, ni una
    igual a una credencial que ya existe.
  - Si en otro equipo tuyo se cambió a la vez la contraseña del equipo de
    origen, la sincronización pregunta por el baúl; si gana ese lado, la
    contraseña nueva queda como copia propia sin usar y hay que cambiarla en
    la credencial.
  - Si la ficha del equipo de origen estaba abierta con otra contraseña
    escrita, al guardarla se queda con esa y sin la credencial.
  - **Copiar solo la contraseña** no copia el usuario.
- **Desbloquear el baúl con el sistema**:
  - En Linux necesita `secret-tool` (paquete `libsecret-tools`). Si el
    llavero está bloqueado, es el escritorio quien pregunta su contraseña.
    KWallet no se ha probado.
  - Windows Hello lo han visto funcionar usuarios; el CI no tiene Hello, así
    que no hay prueba automática. Hello es solo una puerta: un programa que
    se ejecute con tu cuenta podría descifrar lo guardado.
  - macOS es experimental y no se ha visto funcionar: solo se ha compilado.
    Como la aplicación no está firmada con identidad de desarrollador, el
    llavero puede volver a pedir permiso tras cada actualización.
  - Tras el bloqueo por inactividad el diálogo no se abre solo (como antes):
    se pregunta al sistema cuando lo abres.
- **KeePass**:
  - No se acota la descompresión de la base, porque la hace la librería de
    una vez (el fichero sí está limitado a 64 MiB).
  - No se admiten YubiKey ni los códigos TOTP de Steam.
  - En KDBX 3, una base dañada en el cuerpo se ve igual que una contraseña
    maestra mala.
  - Con `mstsc` (Windows) no se consulta KeePass.
  - Si el servidor rechaza la contraseña de KeePass, la que se escriba a mano
    puede guardarse en el baúl; solo se usará cuando KeePass no esté
    disponible.
  - La pregunta de la contraseña maestra al conectar trae marcada «Guardar
    en el baúl cifrado», como cualquier contraseña.
  - Sin probar: RDP con KeePass de extremo a extremo (sí hay prueba unitaria
    del usuario y la contraseña) y equipos tras saltos.
- **Bitwarden**:
  - La sesión de `bw` (inicio de sesión, verificación en dos pasos,
    servidor) la lleva el usuario en un terminal; GodRemote solo desbloquea
    y bloquea.
  - GodRemote y el usuario comparten el mismo `bw`: el `bw lock` de GodRemote
    bloquea también lo que tuvieras desbloqueado en tus terminales, y si
    bloqueas o desbloqueas `bw` por tu cuenta, GodRemote vuelve a pedir la
    contraseña maestra.
  - Cada lectura arranca `bw`, un programa de Node.js: alrededor de un
    segundo. Las llamadas van de una en una, así que muchas conexiones a la
    vez tardan.
  - `bw` sale a la red por su cuenta: no usa el proxy de salida de GodRemote
    (usa sus propias variables `HTTPS_PROXY`) y exige HTTPS. Con un
    certificado propio hace falta `NODE_EXTRA_CA_CERTS`.
  - Copias en memoria que no se ponen a cero: la contraseña de la entrada,
    mientras dura la conexión (igual que con KeePass); la contraseña maestra
    y la llave, en el entorno del proceso `bw` (que cualquier proceso del
    mismo usuario puede leer mientras dura la llamada) y en copias internas
    al lanzarlo; y lo que guarde el campo de texto de egui.
  - Si GodRemote muere a la fuerza no llega a ejecutar `bw lock`. Aun así, la
    llave de sesión solo existía en su memoria, así que nadie más puede
    usarla.
  - Las claves TOTP de Steam (`steam://`) y HOTP no sirven.
  - En Windows, con el `bw.cmd` de npm, la búsqueda puede rechazar algunos
    caracteres (comillas, `%`).
  - Probado contra un Vaultwarden 1.37.5 con `bw` 2026.11.1 reales y con un
    `bw` de mentira; la entrada que pide la contraseña maestra cada vez,
    solo con el de mentira. Sin probar: Windows y macOS en ejecución (en
    concreto, el `bw.cmd` de npm y el terminal de `bw login` en Windows), el
    servicio de bitwarden.com y las entradas de organización.
- **El túnel de la barra de estado**: solo puede haber un favorito. Si la
  sincronización junta un favorito marcado en cada equipo, vale el primero
  de la lista del gestor. Los avisos de la aplicación ocupan ese sitio
  mientras duran, así que durante una ráfaga el túnel tarda en volver; si
  llegan más de 32 sin dar tiempo a enseñarlos, se pierden los más antiguos.
- **El resumen de la barra del servidor** enseña como mucho dos avisos
  aunque quepan más; los demás van en el «+N», cuya ayuda los lista.
- **Selección con el ratón en el explorador**: el rectángulo solo marca lo
  que se ve; no desplaza la lista mientras se arrastra. Para lo demás están
  `Ctrl+A` y Mayús+clic.
- **Modo sudo del explorador**: necesita el `sftp-server` de OpenSSH en el
  servidor y que el usuario pueda ejecutarlo con `sudo`. No sirve con otros
  servidores SFTP ni con un `sudo` que no acepte `-n`/`-S` (BSD y `doas` sin
  probar), y en FTP no existe. Mientras está encendido, el panel ve y toca
  el servidor como root, también las transferencias. La copia a un servidor
  que no esté abierto en un panel no lo usa. La contraseña no se guarda: al
  volver a encenderlo se pregunta otra vez. Los atributos de un fichero de
  root se copian con el `cp` de GNU: donde no lo hay (BusyBox, BSD), si sudo
  no deja al usuario ejecutar `sh` (o le pide contraseña para eso y no para el
  `sftp-server`), o si en su carpeta puede escribir alguien más que root, se
  guarda igual sin ellos (con las ACL que esa carpeta dé a lo que se crea
  dentro, si reparte alguna), y se avisa si el equipo usa SELinux (no se ha
  probado en uno que lo tenga de verdad). Las banderas de `chattr` y los
  enlaces duros se pierden, y un fichero montado en su sitio (como
  `/etc/hosts` en un contenedor) no se puede guardar: se dice y queda como
  estaba. **👁 Vigilar** y la comparación de carpetas por contenido van siempre
  con el usuario. Cambiar permisos de forma recursiva y los borrados de una
  sincronización siguen deteniéndose en el primer fallo, diciendo en cuál. De
  una operación se detallan como mucho 100 fallos.
- **Perfiles del navegador**: la lista mide las carpetas recorriéndolas, así
  que con un perfil muy grande tarda un momento y, pasadas unas 200 000
  entradas, enseña «más de X». No sigue enlaces simbólicos. La fecha de
  «usado el …» es la del fichero más reciente dentro, no un registro de uso.
- **🔄 Reconectar**: un terminal reconectado empieza con el historial en
  blanco, porque es una sesión nueva. No sale en los terminales locales, en la
  pantalla del servidor X ni en el editor.
- **Entrada al conectar con el escritorio remoto**: si el servidor
  renegocia las capacidades justo después de activar la sesión (lo hacen
  los que imponen su propio tamaño de escritorio), hay unos milisegundos en
  los que lo que se mande se descarta. Los bloqueos del teclado y la
  posición del puntero se le vuelven a decir al terminar, así que se
  recuperan; una tecla pulsada en esa ventana de tiempo sí se perdería.
- **Puntero del escritorio remoto**: se le entrega al sistema a su tamaño
  real, así que no se escala con la imagen remota. En una pestaña
  desacoplada y en las ventanas sueltas del servidor X lo dibuja GodRemote y
  sí se escala. En Windows no se ha podido comprobar que el puntero de
  imagen conserve la transparencia.
- **Texto atenuado del terminal**: no se aclara por encima de lo que eligió
  el programa remoto. Si el color que manda ya tenía poco contraste con su
  fondo, se deja como está en vez de atenuarlo más, pero tampoco se mejora.
  El contraste se mide contra el fondo de la celda: con un fondo decorativo
  detrás del terminal, las celdas sin fondo propio se miden contra el color
  del tema.
- **Zoom del terminal**: es de cada pestaña y no se guarda; al reabrirla
  vuelve al tamaño del tema. No tiene atajo de teclado.
- **Campos numéricos**: la rueda del ratón no los cambia a propósito, para
  no moverlos al desplazar una ventana; se usan las flechas, se escribe el
  número o se arrastra de lado.
- **Gestor de túneles**: un túnel por conexión (dos túneles al mismo equipo
  abren dos conexiones SSH); no cuenta las conexiones ni el tráfico que
  pasan por cada túnel.
- **Navegador tunelizado**:
  - Solo navegadores basados en Chromium (Chromium, Chrome, Edge, Brave).
    Firefox no acepta estas banderas y no se ofrece.
  - El SOCKS5 no lleva autenticación, porque Chromium no la admite (véase
    «Seguridad»).
  - Con un certificado autofirmado (Proxmox y compañía) sale el aviso del
    navegador de siempre y hay que aceptarlo a mano, una vez por perfil.
  - El perfil de un equipo no se borra solo al eliminar el equipo del árbol.
  - Si GodRemote termina de forma anormal (un `kill -9`, un cierre de sesión
    gráfica), la ventana del navegador puede quedarse abierta; sin el proxy
    no llega a ninguna parte, pero hay que cerrarla a mano.
  - La pregunta de «¿Salir de GodRemote?» cuenta las sesiones y los túneles,
    no los navegadores abiertos: esos se cierran sin preguntar.
  - En Windows y macOS no se ha probado a mano: solo se ha compilado.
- **Enlaces**: solo direcciones web, escritas tal cual o marcadas por el
  servidor (OSC 8); no se reconocen rutas de ficheros. Si la línea de una
  dirección escrita tal cual empieza más arriba de lo que se ve en pantalla,
  el trozo visible no se reconoce como enlace. Si el clic con el que traes
  GodRemote al frente cae en un enlace, lo abre.
- **Portapapeles desde el servidor (OSC 52)**: hay un solo portapapeles (las
  selecciones primaria y secundaria también van a él). Más de 1 MiB se
  descarta. Con «Preguntar» solo se recuerda la última petición de cada
  pestaña. En tmux hace falta `set -g set-clipboard on`. Sin probar por
  puerto serie.
- **Enlaces con texto propio (OSC 8)**:
  - Solo `http`, `https` y `ftp`. Los `file://` de `ls --hyperlink` no se
    abren: el fichero está en el servidor.
  - El enlace va atado a las celdas donde se escribió. Lo que mueve el texto
    sin borrarlo (zonas de desplazamiento con margen arriba, insertar o
    borrar líneas, `ESC M`) o lo borra hace que el enlace **desaparezca**, no
    que se mueva.
  - Si una celda deja de tener el mismo carácter, deja de ser enlace: nunca
    aparece uno falso. Pero si un programa vuelve a escribir exactamente el
    mismo texto en el mismo sitio sin borrar antes, se sigue viendo como
    enlace.
  - Al estrechar la ventana se pierde la parte que no cabe, porque vt100
    recorta las filas.
  - Como mucho 500 enlaces vivos, 1000 celdas por enlace y 50 000 en total,
    y direcciones de hasta 2048 caracteres.
  - Una grabación empezada a mitad de sesión no incluye los enlaces que ya
    estaban en pantalla.
  - En tmux hace falta tmux 3.4 o posterior y `terminal-features …
    hyperlinks`.
- **Navegar por las órdenes (OSC 133)**:
  - Hace falta la integración de la shell en el equipo donde corre. Solo se
    ha probado con los fragmentos de bash (5.2) y zsh (5.9); con fish 4 y
    PowerShell, no.
  - tmux 3.4 no reenvía estas marcas, así que dentro de tmux no hay
    navegación ni marcas en el margen.
  - Las herramientas que rehacen el indicador en cada orden (starship,
    powerlevel10k, oh-my-posh) pierden el envoltorio de `PS1`: hay que usar
    su propia opción de OSC 133.
  - Solo en la pantalla normal. Tras `clear` o «Limpiar historial», las
    órdenes anteriores se olvidan. Se recuerdan 2000 órdenes.
  - Solo hay marca en el margen si la shell dijo dónde empezaba la salida y
    con qué código terminó; un Intro en vacío no deja marca.
- **Imágenes en el terminal**:
  - kitty: sin animación, sin marcadores Unicode (`U=1`, lo que usa chafa
    dentro de tmux) ni colocaciones relativas. Solo se acepta la
    transmisión directa: leer un fichero, un fichero temporal o memoria
    compartida de este equipo (`t=f`, `t=t`, `t=s`) se rechaza. Todas las
    imágenes se pintan por debajo del texto.
  - iTerm2: solo imágenes en línea (`inline=1`); un fichero para descargar
    no se guarda. Sin `MultipartFile`. Formatos: PNG, JPEG, GIF (solo el
    primer fotograma), BMP, WebP y TIFF.
  - sixel: se ignora la proporción de P1 (la de los atributos raster sí se
    respeta); 1024 registros de color; redefinir un registro no cambia lo
    ya pintado.
  - Lo que mueve el texto sin borrarlo (insertar o borrar líneas, desplazar
    una zona que no empieza arriba) quita la imagen si mueve toda su zona
    visible, y si mueve solo una parte la deja donde estaba.
  - Límites: cada imagen se guarda con 4096 píxeles de lado y 8,4
    megapíxeles como mucho (y nunca a más del doble de lo que se ve);
    «Copiar imagen» y «Guardar imagen…» dan esa versión, no el original. Por
    terminal, 256 imágenes y 64 MiB (se sueltan las más antiguas). Cada
    secuencia, como mucho 16 MiB (sixel), 48 MiB (kitty y el paso de tmux) o
    32 MiB (iTerm2).
  - El tamaño en píxeles que se cuenta al servidor es el de la letra del
    último terminal pintado (con letras distintas en la vista dividida
    puede no ser exacto); por Telnet y serie no se cuenta.
  - Al reproducir una grabación, la imagen ocupa las celdas que le tocan con
    la letra del reproductor; una grabación empezada a mitad de sesión no
    incluye las imágenes que ya estaban en pantalla.
  - Al desactivar el ajuste, las imágenes que se veían se quitan y no
    vuelven al activarlo.
  - Sin probar: puerto serie, Windows y macOS en ejecución, Wayland sin
    XWayland («Copiar imagen»), `kitten icat`, el `imgcat` de iTerm2, mpv y
    los exploradores de ficheros de terminal (ranger, yazi, lf).
- **Resaltado**: las reglas son las mismas para todos los terminales. Una
  versión de cuatro números (`1.2.3.4`) no se distingue de una dirección IPv4.
  En el terminal no se encuentran textos con caracteres de ancho doble (chino,
  japonés). En **📜 Seguir** también se pinta lo que vaya dentro de una
  dirección web.
- **Aviso de actividad**: solo en los terminales, en los ficheros que se
  siguen y, en un explorador, cuando un fichero que editas fuera ha cambiado
  también en el servidor; un programa que escribe sin parar (`top`, `tail -f`)
  mantiene su pestaña siempre marcada.
- **Disparadores**: trabajan sobre líneas, así que no ven lo que dibuja una
  aplicación a pantalla completa. Una línea en la que pulsas una tecla deja
  de vigilarse hasta su salto de línea. Con salida torrencial solo se miran
  las 2000 últimas líneas de cada fotograma. La «campana» no suena: es la
  marca 🔔 y la petición de atención en la barra de tareas, y esta no se ha
  podido comprobar (se probó sin gestor de ventanas).
- **Aviso de fin de orden**: sin OSC 133 es una heurística, que puede avisar
  de un programa que se queda callado tras «: » o «> » y no reconoce
  indicadores raros salvo que el historial ya los haya visto. Con OSC 133,
  lo que se ejecute dentro de una orden en marcha (otra shell abierta con
  `sudo` o `ssh` que no marque) ni se avisa ni se anota. El umbral mínimo es
  5 s. No se ha probado con shells que traen OSC 133 de serie (fish,
  kitty…), solo con una integración de bash hecha a mano.
- **Grabación y reproductor**: no se graba lo tecleado; lo que no es UTF-8
  se sustituye. La captura inicial no incluye el historial de
  desplazamiento. Retroceder rehace la reproducción desde el principio,
  repartida entre fotogramas; con grabaciones enormes tarda. Máximos al
  abrir: 256 MB, 2 millones de eventos y líneas de 8 MB; las pausas de más
  de una hora se acortan a una hora. No lee asciicast v1. La versión 2 se ha
  cruzado con asciinema 2.4 en los dos sentidos; la 3, solo con ficheros
  hechos a mano según la especificación. El diálogo del sistema para elegir
  un `.cast` no se ha podido probar (sí la lista del menú).
- **Historial de órdenes**: sin OSC 133 no distingue la shell de otros
  programas con indicador propio (mysql, python): también se anota lo que
  se les escribe. Si el indicador de tu shell acaba en `:` o `?`, se toma
  por una pregunta y no se anota nada. Solo equipos del árbol y terminales
  locales; las conexiones rápidas no. Si desde un terminal saltas a otro
  equipo con `ssh`, sus órdenes se apuntan al equipo de la pestaña. De un
  pegado de varias líneas solo se reconoce la primera; de uno entre
  corchetes de varias líneas, ninguna. Si tecleas dos órdenes antes de que
  llegue el eco de la primera, no se anota ninguna. Con indicador a la
  derecha (zsh) la orden se corta al encontrar 10 espacios seguidos. Las
  órdenes de más de 1000 caracteres no se guardan. Desde la interfaz solo se
  ha comprobado con el terminal local; con equipos SSH, en las pruebas
  automáticas.
- Barra de información: solo en terminales SSH (no en Telnet, serie ni en el
  terminal local) y pensada para servidores Linux; en Windows no da datos.
  Un servidor que limite a una las sesiones por conexión (`MaxSessions 1`)
  no deja abrir el canal que necesita.
- **Barra del servidor por equipo y avisos**:
  - La configuración propia viaja con el equipo (sincronización y carpetas
    compartidas), con las rutas validadas igual que al escribirlas. La de
    los equipos de carpetas compartidas o de inventario no se puede
    cambiar, pero sí la general.
  - **Aplicar a todos los equipos** no toca a los que ya tienen la suya.
  - Un disco no pedido que se llena puede tardar hasta un minuto en avisar;
    la CPU avisa tras unos 15 segundos por encima del umbral.
  - En servidores macOS o BSD el repaso de los demás discos usa `mount` en
    lugar de `/proc/mounts`, y no se ha probado contra uno real.
  - Si la ficha del equipo y la ventana de la barra están abiertas a la vez,
    gana lo último que se guarda.
- **Paneles de detalle de la barra**:
  - El % de CPU de cada proceso es el que da `ps`. En Linux es la media
    desde que arrancó el proceso, no el uso de este momento como en `top`.
  - En servidores sin `/proc` (BSD, macOS) no hay memoria, red ni uso por
    núcleo, y el panel lo dice; procesos, discos, usuarios, carga y sistema,
    sí. Esos servidores y BusyBox solo se han probado con salidas grabadas,
    no contra un servidor real.
  - Con el `ps` de BusyBox (Alpine…) puede no salir la lista de procesos.
  - La lista de usuarios es la de `who`, que en contenedores y en algunos
    sistemas no anota las sesiones.
  - Un `df` colgado (un NFS caído) deja el panel de discos esperando.
  - El detalle abre un canal más en la conexión, así que con `MaxSessions 1`
    no funciona.
  - Solo hay un panel abierto a la vez en toda la ventana. Si no cabe encima
    de la barra (ventanas o mitades muy bajas), el contenido se desplaza
    dentro del panel.
- Fondo del terminal: de un GIF animado se usa solo el primer fotograma.
- Snippets: los atajos solo actúan con el teclado en un terminal (no en un
  escritorio remoto ni en SFTP).
- Difusión: se repite el teclado, lo pegado y los snippets, no el ratón. Cada
  terminal recibe las mismas teclas, pero lo que hagan depende de lo que
  tenga en pantalla: conviene que todos estén en el mismo punto.
- Saltos: como máximo ocho encadenados; cada salto se autentica con su
  propia sesión (no hay reenvío del agente SSH entre saltos).
- Sin Mosh.
- **Sincronización**: probada con carpetas locales que hacen de carpeta
  replicada, no con Dropbox, OneDrive, Syncthing ni unidades de red reales,
  ni con tres o más equipos a la vez. Usa un solo fichero que se reescribe
  entero, y la fusión se hace en el hilo de la interfaz: con temas o fondos
  con imágenes grandes puede notarse. Mientras esté abierto el editor de
  equipos o de carpetas, o la ventana de snippets, temas o túneles, lo
  recibido espera a que se cierre. Los conflictos se resuelven por elemento
  entero (lo mío o lo de la carpeta), no campo a campo. Restaurar una copia
  de seguridad en un equipo sincronizado se propaga a los demás como
  cualquier cambio, borrados incluidos (ellos guardan su copia previa).
  Combinar baúles secreto a secreto exige tener el baúl abierto.
- **Carpetas compartidas**: publicaciones y suscripciones son de cada equipo
  (las rutas lo son) y no se sincronizan. Los saltos por equipos de fuera de
  la carpeta no funcionan para quien la sigue (se avisa a ambos); no viajan
  túneles ni órdenes al conectar; «mi usuario / mi clave» solo se aplican a
  equipos SSH/SFTP; no se puede fijar una contraseña común para toda la
  carpeta (a propósito). «Dejar de publicar» no borra el fichero publicado.
  Al dejar de seguir una carpeta con el baúl cerrado, las contraseñas
  guardadas de sus equipos quedan huérfanas en el visor del baúl.
- **Aviso de versión nueva**:
  - La consulta usa el proxy de salida de los ajustes, no el proxy del
    sistema (Windows o PAC). En redes que solo dejan salir por el del sistema
    hay que configurarlo en GodRemote; al menos se ve el motivo del fallo.
  - Si el proxy pide contraseña y está en el baúl, con el baúl bloqueado la
    consulta falla (se ve y se reintenta).
  - Con dos instancias abiertas a la vez, al cumplirse las 24 h pueden
    preguntar las dos (como mucho una petición de más).
  - El detalle técnico del fallo solo se guarda en memoria: tras reiniciar
    quedan el motivo y la hora.
  - Las autoridades del sistema solo se usan para esta consulta y para
    descargar versiones; FTPS sigue con las de Mozilla más la pregunta por la
    huella.
  - Sin probar: la lectura del almacén de certificados en Windows (solo se
    ha compilado), el llavero de macOS, una suspensión real (solo con un
    reloj simulado) y un proxy de empresa real como Netskope (sí una
    pasarela con autoridad propia).
- **Actualizarse solo**:
  - Funciona de la 0.16 en adelante: a la 0.16 se pasa a mano. Una compilación
    sin la clave pública dentro solo avisa.
  - Con el `.deb`, GodRemote deja escrita la orden; no la ejecuta.
  - En macOS, el sistema puede no dejar que se cambie la aplicación («Gestión
    de apps», en Privacidad y seguridad). Al cerrar para actualizar, la
    ventana puede tardar unos segundos en irse, y solo se vuelve atrás si el
    sistema no puede abrir la aplicación nueva; si se cierra nada más abrirse,
    no.
  - Al actualizar no vuelven las pestañas de conexiones sin guardar,
    contenedores, comparaciones ni ficheros abiertos en el editor, ni lo que
    hubiera escrito en los terminales.
  - Si Windows se apaga con GodRemote abierto no se instala nada: queda para
    el siguiente cierre.
  - Si se instala al cerrar y la versión nueva no llega a abrirse la vez
    siguiente, el programa anterior sigue a su lado, con el nombre
    `GodRemote.anterior` (con `.exe` en Windows): basta con devolverle el
    suyo.
  - Una copia compilada por ti y llevada a otra carpeta con el nombre
    `GodRemote` no se distingue de una publicada y se actualizaría a la
    oficial: apaga la casilla. Las de la carpeta de cargo y las de
    `cargo install` sí se reconocen.
- **Elevar a root** necesita `sudo` y una shell tipo POSIX en el servidor:
  escribe `sudo -i` y una línea con `printf` e `id -u` por el terminal, así
  que esas dos líneas se ven, y en una shell que no sea de Unix (o si una
  aplicación ocupa el terminal) no funciona. Que la pestaña **deje** de verse
  como root se nota por lo que se teclea (`exit`, `logout`, Ctrl+D): un `exit`
  dentro de otro programa quita el aviso antes de tiempo —más vale eso que
  decir que se es root cuando ya no se es— y basta con volver a elevar. Si se
  sale de root escribiendo algo que GodRemote no reconoce (por ejemplo
  `kill -9 $$`), el aviso se queda hasta reconectar. La contraseña de sudo se
  usa y se suelta, pero mientras se escribe vive en memoria como cualquier
  otro texto de la interfaz.
- **Lo que se suelta sobre un terminal** se sube por una sesión SFTP propia de
  esa pestaña sobre su misma conexión: si el servidor no tiene el subsistema
  SFTP, no se puede subir así (el aviso lo dice). La pregunta de la carpeta de
  inicio y la de «ya existe» solo se ven en la pestaña activa: si se cambia de
  pestaña, la subida espera hasta volver a ella. Se sube a la carpeta que la
  shell anuncie (OSC 7 o el título de la ventana); si anuncia una que no es
  (porque la orden en marcha cambió de carpeta sin anunciarlo), se sube a la
  anunciada.
- **Reabrir una pestaña** la abre de nuevo, no la devuelve como estaba: la
  sesión es nueva, sin su contenido anterior. Solo se recuerdan las cinco
  últimas y solo durante la ejecución: al cerrar GodRemote se olvidan. Las
  conexiones temporales y las rápidas no se reabren porque no están en el
  árbol.
- **La orden `ssh` pegada** se lee con lo que GodRemote sabe hacer: no se
  miran `~/.ssh/config` ni los alias de host, de los saltos encadenados
  (`-J a,b`) solo se usa el primero, y el salto tiene que ser un equipo que ya
  esté en el árbol. Las opciones repetidas se quedan con la primera, y todo lo
  demás se pasa por alto diciéndolo.
- **Soltar en SFTP**: al arrastrar entre paneles no se abre sola la carpeta
  sobre la que te quedas parado («spring loading»); se suelta dentro de ella,
  pero para entrar hay que hacer doble clic. Lo que se suelta desde el
  explorador del sistema sobre la pestaña sigue subiéndose a la carpeta remota
  que se está viendo, no a la que haya bajo el puntero (el sistema no da la
  posición de la misma forma). La comprobación de «no copiar una carpeta
  dentro de sí misma» solo entra cuando los dos paneles enseñan el mismo
  equipo guardado: dos equipos distintos del árbol que apunten en realidad al
  mismo servidor no se reconocen como el mismo sitio. Y las listas no enseñan
  la entrada `..` (para subir está el botón **⬆**), así que no se puede soltar
  algo «en la carpeta de arriba» sin ir antes a ella.
- **Rejilla del terminal**: el ancho de celda se redondea a un píxel entero de
  la pantalla, así que cada letra puede quedar hasta medio píxel más junta o
  más separada que el avance natural de la fuente. Con letras pequeñas, o con
  la pantalla a una escala que no sea la del sistema, el texto puede verse un
  poco más apretado o más suelto que antes, y en una ventana del mismo tamaño
  caben una o dos columnas más o menos. El arreglo da por supuesto que el
  avance de la letra del terminal es el de la «M»: una fuente con ligaduras o
  con pares de ajuste entre caracteres ASCII podría seguir desviándose dentro
  de un trozo largo (con fuentes que no son de ancho fijo el terminal ya pinta
  carácter a carácter y no le afecta).
- **Claves privadas pegadas**: solo se pueden elegir en la ficha de un equipo,
  no en los valores de una carpeta (las carpetas siguen definiendo la clave
  por su ruta de fichero). No admiten certificado detectado solo —no hay
  carpeta donde buscar el `<clave>-cert.pub` de al lado—, aunque un
  certificado indicado a mano sí se usa, y no sirven para una llave de
  seguridad FIDO2 (el texto es solo una referencia y quien firma es la llave,
  por el agente). Al pegar una clave cifrada en PEM o PuTTY no se puede decir
  de qué algoritmo es hasta tener la passphrase; en OpenSSH sí.
- Una **conexión temporal** no tiene historial de órdenes propio, ni
  marcadores del explorador, ni se puede encender con Wake-on-LAN: todo eso es
  de los equipos del árbol. Tampoco se reabre al arrancar ni entra en un
  espacio de trabajo, a propósito. Si se sale antes de cerrar el cliente RDP
  externo, queda su fichero en `rdp/`. El perfil del navegador de una
  **conexión rápida** no se borra solo: sale como **huérfano** en **⚙ Ajustes
  → Conexiones** y se borra desde ahí.
- El **Wake-on-LAN** solo manda a direcciones IPv4 de difusión o de la red
  local: para despertar un equipo de otra red hace falta que su router
  reenvíe la difusión. No hay respuesta posible, así que GodRemote nunca puede
  afirmar que el equipo se haya encendido; lo que hace es probar después el
  puerto de su protocolo. Si la máquina no deja mandar a la dirección de
  difusión, el envío falla y se dice.
- Los **avisos del sistema operativo** en Windows y macOS **no se han podido
  probar**: solo se ha comprobado que compilan. En Windows se usa el globo del
  área de notificación (aparece un icono mientras el aviso está a la vista)
  porque la vía propia de Windows 10 y 11 (`ToastNotificationManager`)
  necesita un identificador de aplicación registrado en un acceso directo del
  menú Inicio, es decir, tocar el instalador. En macOS el aviso lo firma el
  intérprete de AppleScript (`osascript`), no GodRemote, y no se puede saber
  si lo pulsas: ahí el aviso no trae la ventana al frente. En Linux, si solo
  hay `gdbus` y no `notify-send`, el aviso se enseña pero tampoco se entera de
  que lo pulsas; sin ninguna de las dos, o sin sesión de escritorio, no hay
  avisos y los ajustes lo dicen. Mientras un aviso de Linux espera a que lo
  cierres queda un proceso `notify-send` vivo (unos pocos como mucho: solo
  salen cinco por minuto y caducan a los 12 segundos). El aviso de
  transferencia terminada se da cuando la cola de una pestaña del explorador
  se queda vacía, también si la cancelaste.
- El **informe de fallo** no se puede garantizar: si el programa muere de
  golpe (lo mata el sistema, se queda sin memoria, falla el equipo) no hay
  gancho de pánico que valga y no queda informe. En las versiones publicadas
  el ejecutable va sin símbolos, así que la traza puede ser una lista de
  direcciones. Un fallo contenido de una tarea de fondo (el servidor X
  integrado, una base de KeePass retorcida, un descodificador de imágenes)
  también deja informe aunque la aplicación siga funcionando; por eso el aviso
  dice «GodRemote falló la última vez» y no «se cerró solo». Solo se guardan 3
  informes por sesión.
- **Seguir un fichero** pregunta por el tamaño del fichero cada segundo, así
  que lo nuevo puede tardar ese segundo en verse; el servidor no avisa. Solo
  vale para SFTP, no para FTP. Uno seguido como root no vuelve solo, ni tras
  un corte ni al reabrir su pestaña. Se reconoce que el fichero ha rotado si
  se queda más corto de lo ya leído o si desaparece y vuelve; si lo sustituyen
  por otro **exactamente del mismo tamaño**, no hay forma de notarlo. Las
  líneas se cortan a 2000 caracteres y solo se guardan las últimas N
  (ajustable); lo que se vaya no se recupera. Lo recibido vive en memoria: al
  cerrarlo se pierde si no se ha guardado. Su pestaña se marca con actividad
  cuando llegan líneas, pero no tiene campana ni aviso del escritorio como un
  terminal. Al reabrirla (al arrancar, desde un espacio de trabajo o con
  `Ctrl+Mayús+Z`) se vuelve a leer el final del fichero, no lo que había en
  pantalla.
- **Comparar ficheros** hereda los límites del editor integrado: hasta 4 MB,
  nada de ficheros binarios ni con líneas de más de 20 000 caracteres (se dice
  por qué en vez de pintar basura). Compara línea a línea: no marca lo que
  cambia **dentro** de una línea. Las líneas más anchas que su columna se
  recortan (no hay desplazamiento horizontal ni ajuste de línea). Si los dos
  ficheros son grandes y distintos de arriba abajo, no se emparejan sus
  líneas: se enseñan enteros uno frente a otro, se dice, y entonces no se
  puede copiar «este bloque» (sí el fichero entero). Su pestaña no entra en
  los espacios de trabajo ni se reabre al arrancar, y `Ctrl+Mayús+Z` no la
  recupera: son dos ficheros, cada uno con su equipo, y al volver a abrirla
  habría que leerlos otra vez, con lo que podrían ya no ser los mismos.
- **Copias programadas**: solo se ejecutan con GodRemote abierto; si al equipo
  le tocaba mientras estaba cerrado, la copia se hace al arrancar, en cuanto
  contestas al baúl. Cada tarea no se solapa consigo misma, pero varias tareas
  pueden coincidir y no hay un tope de copias a la vez. Si el equipo necesita
  una contraseña que no está en el baúl (o el baúl está bloqueado), la pasada
  no se hace: lo dice en el resultado y no se queda colgada. El motivo
  guardado de la última pasada se queda en el idioma en que se escribió. No se
  sincronizan con los demás equipos del usuario (sus rutas son de esta
  máquina) ni viajan en las carpetas compartidas.
- **Vigilar ficheros del servidor**: las miradas solo corren con GodRemote
  abierto (al arrancar, en cuanto contestas al baúl, se mira lo que estuviera
  vencido). De los ficheros de más de 4 MB solo se comparan la fecha y el
  tamaño, y no se guarda copia, así que de esos no se puede enseñar qué
  cambió. Solo se pueden vigilar ficheros de equipos **guardados** con SSH: no
  de una conexión rápida ni temporal. Hasta 50 ficheros vigilados, con rutas
  de hasta 1024 caracteres. Un cambio que deje el fichero con el mismo
  contenido, el mismo tamaño y la misma fecha es indistinguible de no haber
  cambiado. No dice **quién** lo cambió: eso lo sabe el servidor, no
  GodRemote.
- **Perfiles de red**: la detección mira solo la configuración de esta máquina
  (sufijos DNS, red inalámbrica y si resuelven unos nombres), nunca la red, así
  que no distingue dos sitios que se vean igual desde el sistema; en Windows
  solo conoce el dominio del equipo (`USERDNSDOMAIN`), no la lista de búsqueda
  completa. Un perfil acota el árbol rellenando el buscador con una vista
  guardada, no con un filtro propio. Los saltos del perfil no se aplican a los
  escritorios remotos que se abren con el cliente del sistema, que no sabe de
  saltos. Hasta 20 perfiles.
- **Crear equipos de una lista**: de una orden `ssh` pegada se entiende lo
  mismo que en la conexión rápida; las opciones raras (`-o …`) se pasan por
  alto y se avisa. El **salto** de una orden pegada tiene que existir ya en el
  árbol para quedar enganchado; si no, se avisa y el equipo se crea sin salto.
  El color y la autenticación se eligen para toda la lista, no por línea.
- **Copiar como orden ssh**: no lleva secretos a propósito (ni contraseña, ni
  claves pegadas en el baúl, ni nada de KeePass o Bitwarden), ni el método de
  autenticación: al volver a pegarla se usa el que elijas. De los saltos
  encadenados, al volver a pegarla solo se recupera el primero (la orden sí los
  lleva todos en `-J`). RDP, VNC, Telnet, serie y FTP no se pueden escribir
  como una orden `ssh`: se avisa en vez de copiar algo que no serviría.
- **Panel de actividad**: solo cuenta lo que pasa **en esta sesión** de
  GodRemote: no se guarda en disco y, al cerrar la aplicación, no queda nada
  en marcha ni ningún fallo anotado. Una mirada a un fichero vigilado dura un
  momento y no se puede cortar: su fila no ofrece «⏹ Parar» (dejar de vigilar
  un fichero concreto se sigue haciendo en «👁 Ficheros vigilados»). Si un
  navegador tunelizado se cierra por un fallo, su fila queda como terminada,
  no como fallida; el motivo se avisa en la barra de estado, donde estaba
  antes. Las filas de las transferencias salen de la cola del explorador: al
  cerrar su pestaña dejan de contarse, y de una pestaña con muchísimas solo se
  cuentan los 60 lotes más recientes (los que están en marcha nunca se
  descartan). La difusión sale como «en marcha» mientras esté encendida,
  aunque no se esté escribiendo. Hasta 200 filas.
- **Modo presentación**: solo cambia lo que se pinta, así que lo que ya estaba
  escrito en el terminal al ponerlo (también los mensajes de conexión de
  GodRemote) no cambia. Un nombre que GodRemote no conoce, dentro de un
  mensaje de un programa de fuera, solo se tapa si tiene forma de destino:
  `usuario@equipo`, `esquema://equipo`, `//equipo/recurso` o `equipo:/ruta`.
  La correspondencia equipo → «equipo-3» vale mientras GodRemote está abierto;
  al cerrarlo se reparte otra vez recorriendo el árbol, así que un árbol que
  no cambia da los mismos números, y cambiar de idioma con el modo puesto los
  reparte de nuevo (los marcadores llevan la palabra del idioma en uso). Los
  nombres y las direcciones sueltas se numeran por separado: `equipo-2` y
  `10.0.0.2` pueden ser equipos distintos. En la ventana del diagnóstico, los
  números de la pantalla y los del informe que se copia con «Ocultar nombres y
  direcciones» pueden no coincidir.
- **Inglés**: la traducción se ha revisado a ojo ventana por ventana en
  Linux, no la ha revisado un hablante nativo. Los mensajes de error que
  vienen del sistema operativo o de las librerías (casi siempre en inglés)
  se enseñan tal cual en los dos idiomas. Las capturas de este documento
  están en español.
- **Tema según el sistema**: comprobado a mano solo en Linux, con el portal
  de escritorio de GTK/GNOME. En Windows y macOS se ha visto en las máquinas
  de las pruebas automáticas, que están en modo claro: la aplicación arranca
  allí con el tema claro (sin detección quedaría el oscuro). El modo oscuro
  y el cambio en marcha no se han visto en esos sistemas. En Linux se
  pregunta con las herramientas del propio escritorio (`gdbus`, `dbus-send`
  o `busctl`, y `gsettings`): sin ninguna de ellas, o sin sesión de
  escritorio, no se detecta y queda el tema fijo. Con KDE Plasma no se ha
  probado.
- A mano solo se ha usado en Linux (X11). En Windows y macOS se compila,
  pasa sus pruebas automáticas en cada cambio (entre ellas la del terminal
  local) y se comprueba que la aplicación abre y pinta su ventana —en
  Windows, en una máquina sin tarjeta gráfica, con el modo por software de
  DirectX—, pero la interfaz no se ha manejado allí: quedan sin comprobar a
  mano, por ejemplo, la detección de shells, arrastrar ficheros desde el
  explorador, el reenvío del agente en Windows y todo lo de Pageant. Tampoco
  se han visto funcionar allí el panel de estado y sus comprobaciones
  programadas, los disparadores, la grabación y reproducción de sesiones, el
  historial de órdenes, lo nuevo del servidor X, la sincronización, las
  carpetas compartidas, la interfaz en inglés, las etiquetas, favoritos y
  vistas, las salidas agrupadas, tmux, el editor de ficheros remotos,
  KeePass, Bitwarden, la ruta del agente SSH, el portapapeles, los enlaces
  OSC 8 y la navegación por las órdenes del terminal, los espacios de
  trabajo, el diagnóstico de conexión, FTP, las carpetas de inventario, la
  copia entre servidores y la comparación de carpetas SFTP, lo nuevo de la
  0.11 (arrastrar en el árbol, la barra de título integrada, los atajos y la
  selección del terminal, la detección de la distribución de teclado del
  RDP, el keepalive, las credenciales guardadas, el panel izquierdo con
  otro servidor, el editor con ficheros de 4 MB, los paneles de detalle de la
  barra y las autoridades del sistema en el aviso de versiones), lo nuevo de
  la 0.16 (otra consola, «Conectar con todos», los enlaces con un clic, las
  reglas de resaltado, la pregunta por una clave cambiada, los algoritmos SSH
  antiguos, la vuelta de los exploradores tras un corte, los ficheros abiertos
  como root, **Teclear**, las notas, la ventana como se dejó, una pregunta
  cada vez, actualizarse solo, las novedades y la felicitación) ni la apertura
  desde fuera (en Windows, la tubería entre ventanas, el registro de los
  esquemas y la ayuda sin consola). Sus pruebas automáticas sí pasan en los
  tres sistemas, salvo las que necesitan servidores de Unix. El RDP integrado
  sí se prueba contra un Windows de verdad, pero solo con la prueba automática
  del CI (véase «RDP integrado»). Sigue siendo experimental el desbloqueo del
  baúl con Touch ID, que solo se ha compilado; en macOS, además, los enlaces
  `ssh://` no llegan a la aplicación. Las carpetas de AWS, Azure, Google Cloud
  y Proxmox solo se han probado con respuestas simuladas de sus herramientas.

## Pruebas

```bash
cargo test
```

```bash
cargo test --manifest-path reforzado/Cargo.toml --target-dir target
```

La segunda orden pasa las mismas pruebas (menos las del RDP integrado, las de
FTP, la de los certificados del aviso de versiones y la de la actualización)
con la edición «SSH reforzada», es decir, contra russh 0.65.4.

- Pruebas unitarias del modelo y la herencia por carpetas, baúl, claves
  (también certificados y llaves de seguridad), códigos TOTP (vectores de la
  RFC 6238, base32 y `otpauth://`), terminal (búsqueda, reinicio, carpeta de
  trabajo), registro de sesiones, disparadores, marcadores de la shell
  (OSC 133) y fin de orden, grabaciones asciicast (también ficheros
  hostiles), historial de órdenes, temas, tipos de letra, fondos, barra de
  información, panel de estado (alertas, tendencia, orden y filtro),
  snippets (atajos y variables), difusión, vista dividida, importadores,
  copia de seguridad, enlaces y reglas de resaltado (direcciones IP y MAC,
  expresiones regulares y lo que tardan), Telnet, X11, servidor X (cursores,
  minimizar, XKB, XInput 2, ventanas sueltas y peticiones al azar que no deben
  tumbarlo), túneles, VNC y RDP (también el cambio de tamaño, los ficheros del
  portapapeles frente a servidores que mienten y el sonido). También la
  búsqueda por etiquetas, las vistas y los recientes, los enlaces y argumentos
  de la línea de órdenes (con unas 50 entradas hostiles), tmux, el editor de
  ficheros remotos (formatos, sangría, resaltado con texto raro, búsqueda,
  guardado y conflictos), KeePass, el desbloqueo con el sistema (con un
  almacén de pruebas), las salidas agrupadas y su diff, las comprobaciones
  programadas, los inventarios (YAML, INI de Ansible con sus rangos y
  precedencias, adaptadores de las nubes y Proxmox) y la comparación y los
  marcadores SFTP. Y de la 0.10: lo que contesta `bw` (también malformado,
  enorme o muy anidado) y sus errores reales; OSC 52, OSC 8 y OSC 133 con
  flujos de bytes reales (troceados byte a byte, desmedidos, con
  desplazamiento, historial y cambio de tamaño, y sesiones grabadas de bash
  5.2 y zsh 5.9); las imágenes sixel, kitty e iTerm2 con los bytes reales de
  chafa, img2sixel y timg (troceadas, malformadas, con cabeceras gigantes,
  bombas de descompresión, `t=f` rechazado, borrado, desplazamiento,
  historial, pantalla alternativa, límites y respuestas a DA1,
  `CSI 14/16/18 t` y XTSMGRAPHICS); los espacios de trabajo (ficheros viejos,
  dañados u hostiles, `--espacio` y su fusión en la sincronización, y sus
  ventanas con un arnés de egui); el ocultado y el formato del informe de
  diagnóstico, y Telnet, VNC, RDP (X.224) y serie contra servidores falsos; y
  el FTP (listados `LIST` de Unix y Windows, `MLSD`, respuestas de varias
  líneas, `PASV`/`EPSV` que nunca usa una dirección ajena y nombres que no
  cuelan órdenes). Y de la 0.11: el árbol (dónde se puede soltar, mover y
  reordenar, herencia del color, texto de la marca de salto con saltos
  heredados o borrados, el color al publicar una carpeta compartida); la fila
  de pestañas (dejar a la vista, flechas, arrastre junto al borde), las zonas
  de redimensionado y la barra de arriba con poco ancho, y el contraste del
  tema claro; el mapa de teclas (choques, ficheros viejos o rotos, el Ctrl
  derecho), copiar y pegar con y sin selección y los límites de palabra del
  doble clic (rutas, IP, URL, rutas de Windows, caracteres anchos, líneas
  partidas); las distribuciones de teclado del RDP (cada tabla, los formatos
  de XKB, GNOME, KDE, `localectl`, consola, macOS e idioma, y el texto con
  AltGr y Mayús) y la subida de ficheros contra el extremo servidor de IronRDP
  (de 1 a 20 ficheros de hasta 50 MiB, datos pedidos antes que la lista,
  bloqueos, pegado cancelado, nombres repetidos o que no caben en UTF-16); el
  keepalive y las credenciales guardadas (herencia, cambiar y borrar, JSON,
  carpetas compartidas); el área de texto del editor contra 600 cambios al
  azar, deshacer agrupado y con tope, teclas y ratón; el panel izquierdo del
  explorador con un cliente simulado; el aviso de versiones con un reloj
  simulado (reintentos, consulta con la aplicación abierta, una versión
  retirada se olvida, vuelta de la suspensión, reloj que va hacia atrás,
  `version.json` viejos y futuros); y el análisis de los paneles de detalle
  con salidas reales y hostiles de `ps`, `who`, `ip`, `ifconfig` y `mount`
  (números imposibles, caracteres de control, 5000 líneas de 2000 caracteres).
  Y de la 0.12: la selección atada al texto (desplazamiento solo hacia arriba
  y hacia abajo con su velocidad, texto copiado a través del historial, salida
  nueva y rueda durante el arrastre, recorte del historial, limpiar la
  pantalla, pantalla alternativa, `Mayús+clic`); la tecla Opción, AltGr y Alt
  con el sistema como parámetro (macOS de fábrica y como Meta, Windows y
  Linux), también en el escritorio remoto; la barra del servidor por equipo
  (propia, de la carpeta o general, JSON viejo y nuevo, rutas que llegan
  sincronizadas o compartidas) y el resumen de avisos (orden, «+N», recorte,
  la orden que repasa los discos ejecutada en `sh`); y la reutilización de
  contraseñas de otros equipos (qué entra en la lista, convertir, copiar,
  carpetas que heredan, fallo al guardar el árbol, carpetas compartidas y
  sincronización); el buscador de los ajustes (tildes, mayúsculas, principio
  de palabra, sinónimos, inglés y original, que cada apartado tiene su
  categoría y que pintar una categoría no cambia ningún ajuste). Y de la 0.14:
  el atenuado del terminal (sobre el fondo del tema y sobre fondos puestos por
  la aplicación, con `inverse` y con selección, que nunca baja la opacidad y
  que siempre llega al contraste mínimo) y el aviso del zoom; el rango de la
  selección del explorador con la lista ordenada y filtrada y el rectángulo;
  la recogida de errores y su recorte; el armado de las órdenes de sudo solo
  con constantes, contra nombres hostiles; qué túnel enseña la barra de estado
  y el turno de los avisos; el recorte a dos avisos y «+N»; las flechas de los
  campos numéricos movidas de verdad en un contexto de egui; qué entradas del
  menú del editor salen activas; y el puntero del escritorio remoto, mirando
  qué pide la interfaz al sistema en cada caso. Y de la 0.16, la felicitación
  de Navidad y de Año Nuevo: las fechas con sus bordes, una vez al día, los
  casos en que no sale, que la tecla y el clic que la quitan no llegan a lo de
  detrás, que nada se sale ni se pisa de 760×480 a 4K en los dos idiomas, y
  que el mismo instante se pinta siempre igual.
- `tests/auth_methods.rs`: contraseña y keyboard-interactive contra un
  servidor SSH en el propio proceso, y que una conexión temporal no vuelve a
  enviar la contraseña que se corrigió.
- `tests/ssh_integration.rs`: clave con passphrase, verificación de host,
  shell y SFTP contra un `sshd` real.
- `tests/changed_key.rs`: un `sshd` real que cambia de clave: cancelar lo deja
  todo igual, sustituir cambia solo lo suyo y conecta, y el `ssh` del sistema
  entra después sin quejarse; ninguna de las claves de antes, sea del tipo que
  sea, vuelve a valer; líneas con varios nombres, comodines y hash;
  saltos; dos conexiones a la vez; otra clave con la pregunta abierta; clave
  revocada; fichero de solo lectura; reconexiones y ficheros seguidos, que no
  preguntan; y cerrar el terminal con la pregunta abierta.
- `tests/ssh_certificates.rs`: certificados OpenSSH, firmados con
  `ssh-keygen -s`, contra un `sshd` real que confía en una autoridad
  (`TrustedUserCAKeys`): Ed25519, ECDSA y RSA, clave con passphrase,
  certificado en otra ruta, caducado, aún no válido, de otro usuario, de
  otra autoridad, fichero que no es un certificado y certificado cargado en
  el agente.
- `tests/totp_autofill.rs`: segundo factor contra un servidor SSH en el
  propio proceso que rechaza los códigos repetidos: contraseña y código
  juntos, clave y código, contraseña y luego código, sin secreto, secreto
  equivocado, tres fallos y dos conexiones seguidas.
- `tests/pasted_key.rs`: claves privadas pegadas en el baúl contra un `sshd`
  real: con passphrase y sin ella entran igual que desde su fichero, sin
  preguntar nada y sin que se escriban en ningún sitio, y con la passphrase
  equivocada no entran. Y una conexión temporal, con la clave solo en memoria,
  que no deja nada en el baúl, ni en los recientes, ni en el árbol.
- `tests/temporary_connection.rs`: «⌛ Conexión temporal» en «Nueva sesión»,
  con la ficha pintada sin ventana y pulsando sus botones: no cambian ni el
  árbol, ni el baúl, ni los recientes; sale como un equipo guardado en la
  carpeta elegida; solo lleva el secreto del método elegido; el botón no está
  al editar; la fila cabe en los dos idiomas; y conecta a un `sshd` real con
  una clave pegada.
- `tests/temporary_traces.rs`: de una conexión temporal no queda nada, con la
  aplicación entera sin ventana, un `sshd` real y un navegador y un `docker`
  de mentira: ni el perfil de su navegador, tampoco si se abrió desde sus
  contenedores o al salir, ni ficheros vigilados. Hace falta ejecutarlo como
  root.
- `tests/security_keys.rs`: llaves FIDO2 a través del agente contra un
  `sshd` real, sin hardware. Una parte usa un agente de mentira con una
  llave simulada en software (incluida la llave que no firma) y corre
  siempre; la otra usa el `ssh-agent` real con `sk-dummy`, el proveedor de
  pruebas de las fuentes de OpenSSH, y solo corre si se indica en
  `GODREMOTE_SK_PROVIDER`.
- `tests/ssh_features.rs`: uno y varios saltos encadenados (tres `sshd`
  reales), túneles `-L`/`-R`/`-D` y X11; Telnet contra un `telnetd` real,
  directo y a través de dos saltos.
- `tests/browser.rs`: el navegador tunelizado de punta a punta. Monta un
  servidor HTTP mínimo en `127.0.0.1` («la web del servidor»), levanta el
  proxy SOCKS5 sobre un `sshd` real y lanza un Chromium de verdad sin
  ventana con las banderas que construye el programa: la página del servidor
  llega por el túnel, **sin `--proxy-bypass-list=<-loopback>` no llega**, y
  con esas mismas banderas por el camino directo sí llega (para que la
  prueba no pase en falso si el navegador no arrancara). Y que al cerrar la
  ventana se va su túnel. Y que un enlace pulsado en un terminal llega al
  navegador que ya está abierto, con un programa de mentira y con el Chromium
  de verdad en una pantalla virtual (Xvfb).
- `tests/sftp_sudo.rs`: el modo sudo del explorador contra un `sshd` real,
  con un usuario que no puede ni listar la carpeta de root: sin sudo falla,
  con sudo lista, descarga, sube, cambia permisos, renombra y borra, y al
  apagarlo se vuelve a lo que puede el usuario. Un fichero llamado
  `aqui-$(touch MARCA)-no` (con acentos graves, comillas, `;`, saltos de
  línea y algo que parece una opción) **no ejecuta nada**: se busca la marca
  en todas las carpetas donde podría haber caído. Y los tres casos de error:
  sin derecho a sudo, con contraseña correcta y con contraseña equivocada. Y
  que lo que cuenta es el permiso para el `sftp-server`, no para otras
  órdenes.
- `tests/sftp_root.rs`: editar, seguir y comparar como root contra un `sshd`
  real, con sudo con y sin contraseña: dueño, permisos y atributos tras
  guardar, enlace simbólico, corte con cambios sin guardar, contraseña
  equivocada, cerrar el explorador, y la aplicación entera sin ventana con las
  marcas y la pestaña que vuelve parada.
- `tests/sftp_outage.rs`: el explorador que se queda sin conexión, con la
  aplicación entera sin ventana y un `sshd` y un vsftpd detrás de un repetidor
  que corta: vuelve solo a sus carpetas (también con un servidor en cada
  panel, desde un terminal, con el baúl bloqueado y en un espacio de trabajo),
  no insiste sin secreto guardado, sube lo guardado durante el corte o
  pregunta si ha cambiado en el servidor, deja reanudar una subida cortada y
  no recupera el modo sudo. Hace falta ejecutarlo como root.
- `tests/tunnel_manager.rs`: gestor de túneles contra un `sshd` real: local,
  SOCKS a través de un salto y remoto, sin terminal; parar y volver a
  iniciar, puerto ocupado, caída de la conexión y servidor apagado.
- `tests/xserver_integration.rs`: el servidor X integrado contra clientes X
  reales —los clásicos (`xterm`, `xclock`, `xeyes`, `xcalc`, `xlogo`,
  `xmessage`, `xev`…) y aplicaciones GTK 3, GTK 4 (`zenity` y
  `gtk4-widget-factory`), Qt 5, Tk, Motif y Java (Swing)—: dibujo, RENDER,
  ventanas con forma, RANDR, teclado, ratón, forma del puntero,
  portapapeles, gestor de ventanas (mover, redimensionar, maximizar,
  minimizar y volver, también una ventana Qt 5 que se minimiza sola),
  ventanas sueltas (con `xterm`) y autenticación por cookie.
- `tests/agent_and_proxy.rs`: el equipo remoto lista las claves del agente
  local solo cuando se pide el reenvío, el listado de lo que hay cargado en
  el agente coincide con el de `ssh-add -l`, y SSH a través de un proxy HTTP
  con sus excepciones, contra un `sshd` real.
- `tests/sftp_features.rs`: permisos (también recursivos y sin seguir
  enlaces), reanudar subidas y descargas, conflictos, sincronización en sus
  tres modos con y sin borrado, y que nada sale de las carpetas elegidas,
  contra un `sshd` real.
- `tests/sftp_servers.rs`: copiar de un servidor a otro contra dos (o tres)
  `sshd` reales, por la conexión de otra pestaña y conectando aparte:
  fichero grande, árbol con espacios y UTF-8, cancelación y reanudación,
  destino de solo lectura, intentos de salir del destino (`..`, barra
  invertida, nombre que no es UTF-8, enlaces) y comparación de carpetas
  (también por contenido con `sha256sum`, y un servidor solo SFTP donde no
  se puede).
- `tests/sftp_panes.rs`: el explorador con un servidor en cada panel, contra
  dos `sshd` reales: navegar el panel izquierdo y copiar en los dos sentidos
  un fichero de 12 MB y carpetas con subcarpetas, espacios y eñes;
  conflictos; cancelar y reanudar con 48 MB. Con vsftpd (solo en la edición
  completa), también SFTP→FTP, FTP→FTP y FTP→SFTP, con cancelar y reanudar.
- `tests/sftp_drop.rs`: arrastrar varios ficheros de un servidor a otro, con
  el explorador pintado sin ventana y dos `sshd` reales: soltados encima de
  una carpeta del otro panel acaban dentro de ella, y soltados en el hueco de
  la lista, en la carpeta que se está viendo.
- `tests/sftp_follow_copies.rs`: seguir un fichero que crece contra un `sshd`
  real, con un corte de la conexión en medio: ninguna línea se pierde ni se
  repite. Y una copia programada: deja los ficheros donde debe, la segunda vez
  no copia nada y solo borra lo que sobra si se le pide.
- `tests/watch_file.rs`: vigilar un fichero contra un `sshd` real: un aviso
  por cambio y uno solo, también si deja el mismo tamaño y la misma fecha; la
  copia de antes, para comparar; el fichero que desaparece y vuelve; y un
  equipo que pide una contraseña que no hay no deja la mirada esperando.
- `tests/sftp_bookmarks.rs`: marcadores SFTP: se guardan con su equipo, se
  leen de ficheros antiguos y ajenos (acotados), viajan con la
  sincronización (los locales no) y se publican, saneados, en las carpetas
  compartidas.
- `tests/remote_edit.rs`: editor de ficheros remotos contra un `sshd` real:
  cargar, guardar y releer, dueño y permisos, enlace simbólico, CRLF, BOM y
  salto final, rechazo de lo que no es texto o no cabe, cambios en el
  servidor entre cargar y guardar, servidor que no deja renombrar, carpeta
  sin permiso de escritura, y conexión prestada por otra pestaña o propia.
- `tests/fleet.rs`: una orden en varios equipos contra un `sshd` real:
  salida, códigos, límite en paralelo, tiempo máximo, cancelación y salidas
  agrupadas.
- `tests/view_fleet.rs`: «Ejecutar una orden en sus equipos» sobre una vista
  guardada, contra un `sshd` real: corre en los equipos que cumplen la
  vista, estén en la carpeta que estén, y en ninguno más.
- `tests/connect_all.rs`: «Conectar con todos» con la aplicación entera, sin
  ventana y pulsando en ella, contra equipos de mentira y un `sshd` real: de
  cuatro en cuatro, parar, aprovechar las abiertas, mosaico y difusión, baúl
  bloqueado, ocho equipos a la vez y que una contraseña a medio escribir no se
  reparte entre dos preguntas. Solo en Linux.
- `tests/dashboard.rs`: panel de estado contra `sshd` reales (varios
  equipos, puerto cerrado, caída y vuelta, tope de conexiones, credenciales,
  servidores sin datos, salto).
- `tests/dashboard_checks.rs`: comprobaciones programadas contra `sshd`
  reales: pasar y fallar, aviso tras varios fallos y recuperación, sin avisos
  repetidos, tiempo máximo, condiciones por texto y por número, equipo
  caído, ni una conexión de más, turnos con más equipos que conexiones y
  ningún proceso atascado en el servidor.
- `tests/containers.rs`: contenedores contra un `sshd` real con `docker`,
  `podman`, `kubectl` y `sudo` simulados (contestan con salidas grabadas de
  las herramientas reales): listas, acciones, `sudo -n`, shell y registro
  dentro del «contenedor», la conexión por la que salen sus enlaces y nombres
  hostiles que no llegan a ejecutarse.
- `tests/console.rs`: otra consola por una conexión ya abierta contra un
  `sshd` real que cuenta las entradas: una sola para las dos, la misma carpeta
  (con espacios y acentos), `MaxSessions 1`, cerrar la primera, un corte, los
  túneles, las aplicaciones gráficas, el agente, tmux y desde el explorador. Y
  que la conexión dura mientras alguien la use, la abriera quien la abriera.
- `tests/tmux.rs`: tmux contra un `sshd` real: listar sesiones (también con
  nombres hostiles), engancharse o crear, volver a la misma tras cortar la
  conexión a lo bruto, órdenes al conectar (una vez al crear, ninguna al
  volver), cambiar de sesión, duplicar y un servidor sin tmux.
- `tests/terminal_tools.rs`: disparadores, grabación e historial sobre un
  terminal conectado a un `sshd` real: una orden llega al historial y su
  salida dispara un aviso, un disparador contesta una sola vez a una
  pregunta, lo tecleado sin eco no aparece ni en el historial ni en el
  `.cast`, la grabación reproduce la pantalla y una orden larga con
  marcadores OSC 133 avisa con su código de salida.
- `tests/terminal_drop.rs`: ficheros soltados sobre la pestaña de un terminal
  SSH, contra un `sshd` real: van a la carpeta en la que está, también una
  carpeta entera con un nombre hostil dentro, que no ejecuta nada; si no se
  sabe en qué carpeta está, se ofrece la de inicio y no se sube nada hasta
  contestar.
- `tests/terminal_root.rs`: **⬆ Elevar a root** contra un `sshd` real, con un
  usuario de usar y tirar: sin contraseña, con ella, con una equivocada,
  cancelando y sin derecho a sudo. La contraseña no se ve en el terminal, y al
  salir de root se quita el aviso. Una contraseña que llega tarde no se
  escribe en la shell.
- `tests/sync_devices.rs`: sincronización con dos carpetas de configuración
  sobre la misma carpeta compartida: nada legible en ella y convergencia,
  conflictos que esperan respuesta, escrituras simultáneas, fichero a medias,
  dañado o ajeno, un fichero de este equipo dañado que no vacía los demás,
  contraseña equivocada, carpeta ausente, baúl en bloque y en conflicto,
  cambio de contraseña y poda de copias previas.
- `tests/share_folders.rs`: publicar y suscribirse a una carpeta de equipos:
  saneado de ficheros hostiles, no pisar ficheros ajenos, identificadores y
  credenciales propias, actualizaciones y convivencia con la sincronización.
- `tests/tags_sync.rs`: etiquetas, favoritos y vistas entre dos carpetas de
  configuración que sincronizan; los recientes no viajan, la copia de
  seguridad lleva `vistas.json` y no `recientes.json`, y un `vistas.json`
  dañado no se propaga.
- `tests/keepass.rs`: credenciales sacadas de una base `.kdbx` generada en la
  prueba, de extremo a extremo: SSH con contraseña y segundo factor contra un
  servidor en el propio proceso, y VNC contra `x11vnc`.
- `tests/bitwarden.rs`: credenciales de una entrada de Bitwarden de extremo a
  extremo: SSH con contraseña, usuario y TOTP (en base32 y en
  `otpauth://`) contra un servidor en el propio proceso, y VNC contra
  `x11vnc`. Siempre corre con un `bw` de mentira (desbloquear, leer y
  bloquear; la contraseña maestra solo llega a `unlock` y nunca va en los
  argumentos; errores, tiempo límite, salida desmedida, llave caducada y
  carrera entre bloquear y desbloquear). Contra un Vaultwarden y un `bw`
  reales solo si se da su dirección en `GODREMOTE_VAULTWARDEN_URL` (por
  HTTPS, con el registro abierto; hacen falta `bw` y `node`, y con un
  certificado propio, `NODE_EXTRA_CA_CERTS`): registra una cuenta, inicia
  sesión, crea las entradas y comprueba que `bw lock` destruye la clave.
- `tests/agent_path.rs`: la ruta del agente SSH de los ajustes contra un
  `ssh-agent` y un `sshd` reales, con `~` y un espacio en la ruta y
  `SSH_AUTH_SOCK` apuntando a otro agente: se autentica y se reenvía el de la
  ruta.
- `tests/keepalive.rs`: keepalive contra un `sshd` real con tiempos cortos:
  una sesión sin tráfico sobrevive a un `ClientAliveInterval` corto del
  servidor (con el keepalive propio y sin él) y a un cambio de claves cada
  segundo; una conexión que deja de contestar (un proxy TCP que deja de
  reenviar sin cerrar nada) se da por perdida en unos `intervalo × (máximo +
  1)` segundos y la reconexión la reintenta; con «0 sin respuesta» nunca se
  da por perdida; el cierre por `TMOUT` de la shell se explica; y el
  keepalive de TCP queda puesto en el socket de Telnet, VNC, RDP y FTP.
- `tests/old_algorithms.rs`: algoritmos SSH antiguos contra un `sshd` real que
  solo admite lo viejo: sin permiso no se conecta y se dice por qué; con él
  entran el terminal, SFTP, el fichero que se sigue, un túnel y una orden en
  varios equipos, también con ese equipo como salto; con cada algoritmo
  añadido pasan datos en los dos sentidos; un servidor de ahora sigue
  negociando lo de ahora; una clave RSA de usuario entra donde solo se
  entiende `ssh-rsa`; y el diagnóstico lo cuenta. También en la reforzada, que
  no los lleva y lo dice.
- `tests/credentials.rs`: credenciales guardadas del baúl contra un `sshd`
  real: la passphrase de una clave sale de una credencial que usan varios
  equipos y una carpeta, cambiarla la cambia para todos, el usuario puede
  venir de ella y lo que se teclea al fallar no se ofrece guardar. Y la
  contraseña de otro equipo reutilizada: convertida en credencial, los dos
  equipos entran sin preguntar; copiada, sigue valiendo aunque cambie la del
  otro; y lo convertido llega igual a otro equipo sincronizado.
- `tests/terminal_osc.rs`: bash y zsh reales con los fragmentos de «Navegar
  por las órdenes» leídos dos veces (códigos de salida, salida de la última
  orden y `$?` intacto); OSC 52 y OSC 8 a través de tmux por SSH contra un
  `sshd` real (sin `set-clipboard on` no llega nada), OSC 52 por SSH sin
  tmux y por Telnet contra un `telnetd`, y que la petición de lectura no se
  contesta.
- `tests/terminal_images.rs`: `chafa` e `img2sixel` reales, y kitty e iTerm2
  desde `printf`, en bash local y por SSH contra un `sshd` real (comprueba
  que el servidor recibe el tamaño en píxeles); sixel reenviado por tmux 3.4,
  kitty por el paso de tmux y sixel por Telnet. Lo que falte (chafa,
  libsixel-bin, timg, tmux) se omite.
- `tests/workspaces.rs`: espacios de trabajo entre dos carpetas de
  configuración que sincronizan y en la copia de seguridad; y con la
  aplicación de verdad bajo Xvfb y un `sshd`: dos terminales en mosaico se
  guardan como espacio, se cierra todo y `--espacio`, pasado a la ventana
  abierta, devuelve las dos sesiones conectadas y el mosaico. Un espacio que
  no existe termina con 2.
- `tests/diagnostics.rs`: diagnóstico de conexión contra un `sshd` real:
  todo en verde (SSH y SFTP), clave nueva sin guardarla, puerto cerrado,
  nombre que no resuelve, clave de host cambiada, contraseña incorrecta y a
  través de un salto; el informe no lleva la contraseña ni, al ocultar,
  direcciones, usuarios ni rutas.
- `tests/diagnostics_ftp.rs`: diagnóstico de FTP contra un vsftpd real
  (FTPS explícito con certificado nuevo, guardado, igual y cambiado;
  contraseña incorrecta con un solo intento; FTPS implícito; sin cifrar con
  y sin permiso para enviar la contraseña; anónimo; `AUTH TLS` rechazado sin
  bajar a claro; algo que no es FTP; a través de un salto SSH), y con el `bw`
  de mentira, que el diagnóstico de SSH y de FTP y la conexión FTP usan la
  entrada de Bitwarden y que el informe no lleva nada de ella.
- `tests/ftp_servers.rs`: explorador FTP contra un vsftpd real que arranca
  cada prueba: FTPS explícito (con `require_ssl_reuse`) e implícito, sin
  cifrar, anónimo, contraseña equivocada, certificado cambiado (sin nadie
  delante, cancelando y sustituyéndolo), rechazo de bajar a claro y a través
  de un salto SSH. Cubre listar, subir y bajar, reanudar en los dos sentidos,
  carpetas, renombrar, borrar, `chmod` (también recursivo), sincronizar hasta
  «nada que hacer», tres subidas a la vez navegando mientras, y cancelar.
  Necesita vsftpd y openssl y ejecutarse como root (crea y borra
  `/etc/pam.d/godremote-ftp-test` para comprobar la contraseña).
- `tests/os_unlock.rs`: desbloquear el baúl con el llavero del escritorio, de
  verdad: un bus D-Bus propio con su `gnome-keyring-daemon` y `secret-tool`
  (activar, abrir, perfiles separados, cambio de contraseña, olvidar,
  llavero bloqueado o parado, sin `secret-tool`, y que la contraseña no queda
  en claro en el fichero del llavero).
- `tests/launch_instances.rs`: abrir GodRemote desde fuera con la ventana ya
  abierta, con dos procesos reales bajo Xvfb: la segunda invocación le pasa
  sus destinos y termina con 0, lo tecleado se abre (llega la conexión a un
  puerto local), un enlace espera la confirmación y Escape lo cancela, y un
  enlace hostil termina con 2.
- `tests/startup.rs`: el arranque, con la aplicación de verdad bajo Xvfb. Las
  novedades de la versión salen una vez, delante de las pestañas que se
  reabren pero detrás de lo que se pida en la línea de órdenes o del espacio
  de trabajo de arranque, y en una instalación nueva no salen. Las copias
  programadas y los ficheros vigilados esperan al baúl (con un `sshd` de
  pruebas: necesita root).
- `tests/main_window.rs`: la ventana se abre como se dejó, con la aplicación
  de verdad bajo Xvfb: se mueve, se cambia de tamaño, se pliegan dos carpetas
  y se cierra, y en los tres arranques siguientes está igual, sin moverse ni
  un punto. También maximizada y de vuelta (con openbox; sin él se omite), con
  un monitor que ya no está, con el fichero roto y con dos GodRemote a la vez.
- `tests/greeting.rs`: la felicitación con la aplicación entera y un terminal
  local que apunta lo que recibe: sale al abrir, la tecla que la quita no le
  llega a la shell y la siguiente sí, se puede pedir otra vez en la paleta, y
  no sale una segunda vez ni cuando se abre con un destino. Solo en Linux.
- `tests/keyboard.rs`: el teclado va a donde se espera, con la aplicación
  entera sin ventana y terminales locales de verdad: tras pulsar en una barra
  vuelve al terminal, lo que se abre desde la paleta se lo queda, y una
  pestaña en su propia ventana hace lo mismo que las demás. Solo en Linux.
- `tests/presentation.rs`: el modo presentación en la aplicación entera, sin
  ventana y con todos los datos llenos de nombres «zzSECRETO…»: se abre cada
  ventana, se pasa el ratón por encima de todo y no se ve ninguno, ni en
  español ni en inglés; y guardar una ficha conserva los nombres de verdad. No
  corre en Windows.
- `tests/inventory.rs`: carpetas de inventario con herramientas de pega en
  el PATH (`aws`, `az`, `gcloud`, `ansible-inventory`) que devuelven JSON
  grabado con el formato real: crear y rellenar, opciones como argumentos
  sueltos, identidad estable, equipos que desaparecen, sesión caducada,
  herramienta ausente, salida que no es JSON, límites, sincronización y
  publicación rechazada. Si está instalado, los inventarios de ejemplo se
  comparan con lo que da `ansible-inventory --list`.
- `tests/inventory_proxmox.rs`: carpeta de Proxmox contra un `sshd` real que
  hace de nodo, con un `pvesh` de pega: dirección por el agente invitado y
  por los contenedores, máquina parada, plantilla, nodo caído y nodo sin
  `pvesh`.
- `tests/xserver_ssh.rs`: de extremo a extremo: una aplicación lanzada por
  SSH con reenvío X11 (contra un `sshd` real) acaba dibujada en el servidor
  X integrado; cambio de tamaño, parada y rearranque.
- `tests/monitor_integration.rs`: barra de información contra un `sshd`
  real (datos coherentes con los del equipo, y la consulta deja de
  ejecutarse en el servidor al cerrarla). Y los paneles de detalle: cada uno
  recibe sus datos por la conexión real, al pasar de uno a otro o cerrarlo
  su consulta desaparece del servidor (solo cuenta los procesos de ese
  `sshd`), y sin conexión el panel lo dice en vez de quedarse esperando. Con
  dos `sshd`, la ruta propia de un equipo solo se consulta en su servidor,
  cambiarla relanza solo esa consulta, y un ext4 lleno montado en un
  dispositivo de bucle sale como aviso aunque no esté en la lista.
- `tests/vnc_integration.rs`: cliente VNC contra `x11vnc`, directo y a través
  de un salto SSH; y teclear un texto a su ritmo con el teclado
  estadounidense, con el español y con un servidor que solo pulsa las teclas
  que tiene.
- `tests/rdp_integration.rs`: cliente RDP integrado contra
  `freerdp-shadow-cli3` (NLA y solo TLS, confianza en el certificado y su
  cambio, contraseñas, ratón y teclado con la distribución de EE. UU. fijada,
  sesión con el sonido activado; directo y a través de un salto SSH). También
  teclea un texto a su ritmo, lo para a medias y comprueba que las tildes
  llegan como Unicode. Con `setxkbmap`, además, una conexión con la
  distribución española contra la pantalla X puesta en español:
  `@ # | \ [ ] { }`, los signos con Mayús y la ñ llegan tal cual al `xterm`.
- `tests/rdp_windows.rs`: cliente RDP integrado contra un Windows de verdad
  (en el CI, el Escritorio remoto del propio Windows Server): NLA,
  certificado, escritorio, ratón y teclado, cambio de tamaño sin reconectar,
  contraseña mala y luego buena, sesión con sonido y cierre limpio; además,
  como extras que solo avisan (salvo con `GODREMOTE_RDP_WINDOWS_ESTRICTO=1`),
  portapapeles de texto, texto no ASCII, ficheros en los dos sentidos (con
  cinco rondas de subida pegadas en el Explorador remoto: uno, cinco con
  vacío, eñes y espacios, uno de 20 MiB, veinte seguidos y los cinco otra
  vez), tamaño con medidas impares, un tono de 440 Hz, el teclado español (lo
  que va con AltGr y la eñe), **Teclear** con tildes, ñ y € y que
  Ctrl+Alt+Supr abra la pantalla de seguridad. Solo corre si se le dan las
  credenciales en `GODREMOTE_RDP_WINDOWS_USER` y
  `GODREMOTE_RDP_WINDOWS_PASSWORD`.
- `tests/update_check.rs`: el aviso de versión nueva confía también en las
  autoridades del sistema: un servidor TLS local hace de github.com con un
  certificado de una autoridad propia que solo está en el almacén «del
  sistema» simulado (`SSL_CERT_FILE`). Sin ella falla con el motivo de la
  autoridad desconocida; con ella da la versión. También un certificado de
  otro nombre y el puerto cerrado. Solo en la edición completa; necesita
  `openssl`.
- `tests/updater.rs`: la actualización, con programas de verdad y paquetes
  firmados con una clave de prueba. En los tres sistemas se cambia un programa
  que está abierto, se vuelve a abrir, vuelve el anterior si el nuevo se
  cierra al arrancar y no cambia nada si el paquete no es el firmado. En
  Windows, además, se espera a la última ventana; en macOS, la aplicación sale
  de una imagen de disco; y en Linux, GodRemote encuentra una versión nueva en
  un «GitHub» local, la baja y la instala al cerrarse. Solo en la edición
  completa; necesita `rustc` y, en Linux, `Xvfb`, `xdotool` y `openssl`.
- `tests/publicacion.rs`: los guiones con los que se publica una versión
  (`empaquetado/`), ejecutados de verdad. Los paquetes que hace
  `empaquetar.sh` son los que apunta `actualizacion.json`; la firma vale para
  la aplicación, se pegue como se pegue la clave; y una clave que no sirve
  dice por qué y no deja firma. Solo en Linux; necesita `jq`, `ssh-keygen` y
  `dpkg-deb`.

Las pruebas contra servidores reales se omiten solas si falta el programa
necesario (`sshd`, `telnetd`, `socat`, `Xvfb`, `x11vnc`, `tmux`, `xdotool`,
`secret-tool`, `ssh-agent`, `zsh`, `vsftpd`, `openssl`, `setxkbmap`…) o no
se ejecutan como root.

## Estructura

```
src/
  model.rs        árbol de carpetas y sesiones
  tree_look.rs    árbol: arrastrar y soltar, colores heredados y marcas de
                  protocolo y de salto (el dibujo, en ui/tree_look_view.rs)
  tags.rs         etiquetas y búsqueda de equipos (#etiqueta, notas), la
                  misma en el árbol y en los desplegables
                  (ui/host_combo.rs)
  views.rs        vistas guardadas del árbol
  recents.rs      últimas conexiones
  temporary.rs    conexiones temporales: equipos que se usan sin guardarlos
  inventory/      carpetas de inventario: Ansible, AWS, Azure, Google Cloud
                  y Proxmox
  launch/         abrir desde fuera: línea de órdenes, enlaces, registro de
                  los esquemas y una sola ventana
  vault.rs        baúl cifrado
  credentials.rs  credenciales guardadas del baúl, que usan varios equipos;
                  credentials/reuse.rs, reutilizar las contraseñas ya
                  guardadas de otros equipos
  os_unlock/      desbloquear el baúl con el sistema (llavero del escritorio,
                  Windows Hello, Touch ID)
  keepass.rs      credenciales leídas de bases KeePass (.kdbx)
  bitwarden.rs    credenciales leídas de Bitwarden con su herramienta bw
  keys.rs         claves SSH y certificados
  totp.rs         códigos TOTP del segundo factor
  ssh.rs          conexión, saltos, autenticación y shell
  ssh/greeting_limit.rs  el plazo del saludo SSH: un servidor que acepta la
                  conexión y se queda callado
  console.rs      otra consola por una conexión ya abierta, y en qué carpeta
                  empieza
  known_hosts.rs  las claves de los servidores: leer known_hosts como ssh y
                  cambiar solo las de uno
  changed_key.rs  servidor que ha cambiado de clave o de certificado: a quién
                  se le pregunta (la ventana, en ui/changed_key_view.rs)
  keepalive.rs    keepalive de las conexiones (el de SSH y el de TCP)
  old_algorithms.rs  algoritmos SSH antiguos: qué se añade con permiso, qué
                  ofrece un servidor y con cuáles se ha conectado
  agent.rs        agente SSH (OpenSSH, Pageant o el de la ruta de los
                  ajustes) y su reenvío
  tunnels.rs      reenvío de puertos y SOCKS5
  browser.rs      navegador tunelizado: encontrarlo, sus banderas, su perfil
                  y el SOCKS5 sobre la conexión del equipo
  links.rs        por dónde se abre cada dirección de un terminal (el clic, en
                  terminal/links.rs; quien lo atiende, ui/links_view.rs)
  sftp/sudo.rs    abrir otro sftp-server como root por la misma conexión
  sftp/root.rs    la sesión de root con la que se abren ficheros fuera del
                  explorador
  sftp/attributes.rs  SELinux, ACL y atributos extendidos al guardar como root
  tunnel_manager.rs  túneles guardados, con su propia conexión
  x11.rs          reenvío X11
  xserver/        servidor X propio (protocolo, dibujo, fuentes, ventanas,
                  cursores, XKB, XInput 2 y ventanas sueltas)
  xhost.rs        arranque del servidor X integrado bajo demanda
  sftp.rs         cliente SFTP y transferencias
  sftp/           copiar entre servidores (también FTP), comparar carpetas y
                  ficheros (filediff.rs), marcadores, seguir un fichero
                  (follow.rs), copias programadas (schedule.rs), ficheros
                  vigilados (watch.rs), enterarse de que se ha caído la
                  conexión (link.rs), ficheros abiertos en el editor de este
                  equipo (edit.rs) y el rasgo común a SFTP y FTP (RemoteFs)
  ftp.rs          cliente FTP y FTPS (solo en la edición completa)
  ftp/            conexión, TLS, modo pasivo, listados y respuestas de FTP
  remote_edit.rs  editor de ficheros remotos: cargar y guardar por SFTP (la
                  pestaña está en ui/text_editor.rs)
  telnet.rs       cliente Telnet
  serial.rs       consola por puerto serie
  wol.rs          Wake-on-LAN: encender un equipo y esperar a que arranque (en
                  la interfaz, ui/wol_view.rs)
  desktop.rs      interfaz común de los escritorios remotos
  desktop/        ficheros por el portapapeles y teclear un texto a su ritmo
  vnc.rs          cliente VNC
  rdp_client.rs   cliente RDP integrado
  rdp_client/     cambio de tamaño en caliente, ficheros por el portapapeles
                  y sonido del RDP integrado
  rdp.rs          lanzador del cliente RDP externo
  rdp/            distribuciones de teclado del RDP integrado: detección y
                  tablas
  trust.rs        confianza en certificados TLS
  terminal.rs     emulador de terminal y shell local
  terminal/       secuencias que se interceptan antes de vt100: portapapeles
                  del servidor (OSC 52), enlaces OSC 8, órdenes (OSC 133) e
                  imágenes (sixel, kitty, iTerm2); las teclas de copiar y
                  pegar, la selección por palabras y líneas, y la selección
                  atada al texto que desplaza el historial (selection.rs)
  tmux.rs         sesiones de tmux al conectar y al reconectar
  containers.rs   contenedores (Docker, Podman, Kubernetes) de un equipo
  theme.rs        temas y ajustes
  fonts.rs        tipos de letra del sistema
  backdrop.rs     fondo del terminal (texto, ASCII, imagen)
  monitor.rs      consulta del estado del servidor
  monitor/        detalle de cada dato de la barra (órdenes y análisis), la
                  configuración de cada equipo o carpeta (hosts.rs) y el
                  resumen de avisos (alerts.rs)
  dashboard.rs    panel de estado: conexiones persistentes, alertas y tendencia
  checks.rs       comprobaciones programadas del panel de estado
  session_log.rs  registro de sesiones en ficheros
  cast.rs         grabación y reproducción de sesiones (asciicast)
  highlight.rs    enlaces y reglas de resaltado del terminal
  highlight/      direcciones IP y MAC, y expresiones regulares con sus topes
  triggers.rs     disparadores: reglas sobre la salida del terminal
  shell_marks.rs  estado de la shell (OSC 133) y fin de las órdenes
  cmd_history.rs  historial de órdenes por equipo
  macros.rs       snippets de terminal, atajos y variables
  keymap.rs       atajos de teclado de la aplicación y del terminal, que se
                  pueden cambiar; keymap/alt.rs, Alt, AltGr y la tecla Opción
                  de macOS
  menu_layout.rs  disposición de la barra de arriba (orden, grupos, ocultos)
  palette.rs      búsqueda de la paleta de órdenes
  fleet.rs        una orden en varios equipos a la vez
  fleet_groups.rs salidas iguales agrupadas y sus diferencias
  connect_all.rs  conectar con todos: qué equipos, de cuatro en cuatro y qué
                  se cuenta al acabar (la ventana, en ui/connect_all_view.rs)
  workspaces.rs   espacios de trabajo: conjuntos de pestañas con nombre
  activity.rs     registro de lo que corre de fondo, para el panel de
                  actividad (la ventana, en ui/activity_view.rs)
  greeting.rs     felicitación de Navidad y de Año Nuevo: fechas y último día
                  que salió (cómo se ve, en ui/greeting_view.rs y
                  ui/greeting_view/)
  system_notice.rs  avisos del sistema operativo: qué se cuenta y cuándo; en
                  system_notice/, cómo los enseña cada sistema
  diagnostics.rs  diagnóstico de conexión paso a paso y su informe
  diagnostics/    red, sondas de cada protocolo y ocultado del informe
  crash.rs        informe de fallo, cuando GodRemote se cierra solo (el aviso y
                  la ventana, en ui/crash_view.rs)
  mask.rs         tapar nombres, usuarios y direcciones: el modo
                  presentación de la interfaz y el ocultado del informe
  shells.rs       shells locales disponibles
  proxy.rs        proxy de salida HTTP y SOCKS5
  net_profile.rs  perfiles de red: proxy, saltos y agente de cada sitio, y
                  reconocer dónde está la máquina (la ventana, en
                  ui/net_profile_view.rs)
  import.rs       importación de OpenSSH, PuTTY y MobaXterm
  backup.rs       copia de seguridad de la configuración
  paths.rs        dónde está cada fichero de la carpeta de datos
  damaged.rs      ficheros de datos dañados: se apartan antes de escribir
                  encima, y se dice una vez
  sync.rs         sincronización cifrada de la configuración entre equipos
  share.rs        carpetas de equipos publicadas y seguidas
  i18n.rs         idioma de la interfaz; i18n/en/ son las tablas en inglés
  update_check.rs aviso de versión nueva
  update_check/   autoridades de certificación del sistema para el aviso y
                  la descarga
  updater.rs      descargar, comprobar e instalar la versión nueva (las
                  partes, en updater/; la ventana, en ui/updater_view.rs)
  running.rs      el mutex que le dice al instalador de Windows que
                  GodRemote está abierto
  whats_new.rs    novedades de cada versión: su texto (docs/novedades/) y
                  cuáles se han visto ya
  whats_new/      cómo se escribe y se lee ese texto (la pestaña, en
                  ui/whats_new_view.rs)
  system_theme.rs modo claro u oscuro del sistema
  render.rs       con qué se pinta la ventana (DirectX u OpenGL)
  ui/             interfaz (egui); entre lo de la 0.11, titlebar.rs y
                  tab_strip.rs (barra de título integrada y fila de
                  pestañas), keymap_view.rs (atajos), credentials_view.rs,
                  sftp_view/panes.rs (otro servidor a la izquierda; ya no
                  hay sftp_view/copy.rs), text_editor/area.rs (área de texto
                  del editor), server_bar/panels.rs (paneles de detalle),
                  update_view.rs y about_view.rs («Acerca de», que en la
                  0.12 se pinta dentro de los ajustes), detach.rs
                  (pestañas en ventanas propias), menu_bar.rs y
                  menu_editor.rs (barra de arriba y su editor); y de la
                  0.12, settings_view/ (categorías, buscador y apartados de
                  los ajustes), option_key_view.rs (tecla Opción),
                  server_bar/hosts.rs y summary.rs (barra por equipo y
                  resumen de avisos) y credentials_view/reuse.rs
                  (reutilizar contraseñas de otros equipos); y de la 0.13,
                  browser_view.rs (el navegador tunelizado y sus ajustes); y
                  de la 0.14, status_bar.rs (el túnel y los avisos de la
                  barra de abajo), number.rs (los números con flechas) y
                  terminal/dim.rs y notice.rs (el texto atenuado y el aviso
                  del zoom); y de la 0.16, console_view.rs (otra consola en
                  el mismo equipo), notes_view.rs (las notas de un equipo a
                  la vista), main_window.rs (la ventana se abre como se
                  dejó), sftp_view/here.rs («Abrir terminal aquí» y «Copiar
                  la ruta»), sftp_outage.rs, sftp_view/outage.rs y
                  sftp_view/edited.rs (la caída, la vuelta y lo que se edita
                  fuera), root_files.rs (la marca «como root» y de dónde viene
                  el permiso), old_algorithms_view.rs (la casilla de los
                  algoritmos SSH antiguos y lo que ofrece la pestaña que los
                  necesita), highlight_view.rs (las reglas de resaltado),
                  desktop_view/header.rs (la cabecera de un escritorio, que no
                  agranda la pestaña), desktop_view/typing.rs y
                  type_password.rs («Teclear»), modal.rs (una pregunta cada
                  vez, y cada tecla para una sola), refocus.rs (el teclado
                  vuelve a la pestaña tras pulsar en una barra),
                  paste_relay.rs (pegar en las ventanas que no son la
                  principal), refused.rs (lo que un servidor ha rechazado no
                  se le vuelve a enviar solo), settings_save.rs (cuándo se
                  guardan los ajustes) y startup.rs (en qué orden sale cada
                  cosa al abrir)
```

## Privacidad

GodRemote no recoge ni envía datos de uso, y no lleva telemetría ni
publicidad. Solo se conecta a los equipos que tú le indiques; la
configuración y las credenciales se quedan en tu equipo (y, si activas la
sincronización, en la carpeta que elijas, cifradas).

Si usas el **navegador tunelizado**, todo lo que haga ese navegador sale por
el servidor elegido y lo ve ese servidor, incluidas las consultas propias del
navegador (comprobación de versiones, servicios de su fabricante…). Su perfil
guarda las cookies y las sesiones de ese servidor hasta que lo borres; el de
una conexión temporal se borra al cerrarla.

Si GodRemote se cierra solo deja un **informe de fallo** en `informes/` del
directorio de datos (fecha, versión, sistema, mensaje y traza del fallo).
**Ese informe no se envía a ninguna parte**: se queda en tu equipo hasta que
lo borres, y la ventana que lo enseña lo dice. Lleva lo justo para entender el
fallo —el mensaje se recorta y las rutas personales se sustituyen por `~`—,
pero el mensaje de un fallo puede traer datos tuyos: míralo antes de copiarlo
para pedir ayuda. Se guardan los 10 últimos.

De cada **fichero vigilado** se guarda en `vigilados/` una copia de lo último
que se leyó (hasta 4 MB), para poder enseñar qué cambió. Es el contenido de un
fichero de tu servidor, así que se escribe solo para tu usuario, no se
sincroniza, no viaja en las carpetas compartidas y no entra en la copia de
seguridad; al dejar de vigilar el fichero se borra.

Los **avisos del sistema operativo** se los das al escritorio, que suele
guardarlos en su historial: por eso llevan solo el nombre (de la pestaña, del
equipo, del fichero vigilado o de la copia programada) y qué ha pasado, nunca
contraseñas, órdenes ni lo que muestra el terminal (el detalle de una
comprobación, que puede traer una línea de su salida, tampoco sale). Se apagan
en **⚙ Ajustes → General → Avisos del sistema operativo**.

Lo único que hace por su cuenta es **mantenerse al día**: como mucho una vez
al día (al arrancar o con el programa abierto; si falla, se reintenta a los 15
minutos, a la hora y luego cada 6 horas), pregunta a `github.com` cuál es la
última versión publicada. Si hay una más nueva, la descarga de la página del
proyecto en GitHub (`github.com` y `githubusercontent.com`), comprueba la
firma de quien publica GodRemote y la instala al cerrarlo. No envía ningún
dato tuyo. El certificado se comprueba con las autoridades de Mozilla y con
las del sistema. Cada cosa se apaga con su casilla en **⚙ Ajustes → General →
Actualizaciones**: sin la descarga, solo avisa; sin el aviso, no hace ninguna
de las dos. El instalador de Windows lo explica antes de instalar, y la
edición «SSH reforzada» no hace nada de esto. Esas peticiones las recibe
GitHub, que aplica su propia [declaración de
privacidad](https://docs.github.com/es/site-policy/privacy-policies/github-general-privacy-statement).

## Ejecutables sin firmar

Los ejecutables **no están firmados** con un certificado de desarrollador, y
por ahora no está previsto hacerlo. Todos los compila la integración
continua pública (GitHub Actions) a partir del código de este repositorio,
con la receta que hay en `.github/workflows/ci.yml` y `empaquetado/`.

- **Windows**: la primera vez, SmartScreen avisa de que ha protegido el
  equipo. Pulsa **Más información** y luego **Ejecutar de todas formas**.
- **macOS**: la aplicación lleva solo una firma «ad hoc», sin identidad
  (sin ella un Mac con Apple Silicon no la ejecuta), y Gatekeeper no la deja
  abrir la primera vez. Inténtalo una vez, ve a **Ajustes del Sistema →
  Privacidad y seguridad** y pulsa **Abrir igualmente**; en versiones
  anteriores a macOS 15 basta con clic derecho sobre la aplicación →
  **Abrir**. El desbloqueo del baúl con Touch ID sigue siendo experimental
  (véase [Desbloquear el baúl con este equipo](#desbloquear-el-baúl-con-este-equipo)).
- **Linux**: no hay aviso.

Para comprobar que la descarga está entera, compara su suma con la de
`SHA256SUMS.txt`:

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

En macOS, `shasum -a 256 <fichero>`; en Windows (PowerShell),
`Get-FileHash <fichero>`. Las sumas vienen de la misma página que los
ejecutables: detectan una descarga dañada, pero no demuestran de quién es.

Para eso, desde la 0.16 cada versión trae `actualizacion.json`, con el tamaño
y la suma de cada paquete, y su firma, `actualizacion.json.sig`. Es lo que
comprueba GodRemote al [actualizarse solo](#actualizarse-solo), y se puede
hacer a mano con OpenSSH y el fichero
[`claves-actualizacion.pub`](empaquetado/claves-actualizacion.pub) de este
repositorio:

```bash
sed -n 's/^ssh-ed25519 /godremote &/p' claves-actualizacion.pub > firmantes
ssh-keygen -Y verify -f firmantes -I godremote -n godremote-actualizacion \
  -s actualizacion.json.sig < actualizacion.json
```

Si contesta `Good "godremote-actualizacion" signature`, el fichero es de quien
publica GodRemote, y la suma de cada paquete tiene que ser la que dice ahí.

## Licencia

Copyright © 2026 marc-mora.

GodRemote es software libre: puedes redistribuirlo y modificarlo bajo los
términos de la **Licencia Pública General de GNU, versión 3 o (a tu
elección) cualquier versión posterior** (`GPL-3.0-or-later`), publicada por
la Free Software Foundation. Se distribuye con la esperanza de que sea útil,
pero SIN NINGUNA GARANTÍA. El texto completo está en [`LICENSE`](LICENSE) y
va dentro de cada paquete.

Las versiones 0.7.0 y 0.8.0 se publicaron declarando la licencia MIT; la GPL
se aplica a lo publicado después. Las librerías de terceros con las que se
compila conservan sus propias licencias (MIT, Apache 2.0, BSD, ISC, MPL 2.0
y similares, todas compatibles con la GPL versión 3).
