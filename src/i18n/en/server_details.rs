//! (Véase `mod.rs`.) Paneles de detalle de la barra de información del
//! servidor (`src/ui/server_bar/panels.rs`, `src/monitor.rs`).

pub(super) const T: super::Table = &[
    // --- Barra y consulta de detalle ---
    ("Pulsa para ver el detalle", "Click to see the details"),
    (
        "La conexión se ha cerrado",
        "The connection has been closed",
    ),
    // --- Comunes a los paneles ---
    ("📋 Copiar", "📋 Copy"),
    ("✔ Copiado", "✔ Copied"),
    (
        "Copia el detalle al portapapeles como texto separado por tabuladores",
        "Copies the details to the clipboard as tab-separated text",
    ),
    ("Se actualiza cada {n} s", "Updated every {n} s"),
    ("Consultando el servidor…", "Querying the server…"),
    (
        "No disponible en este servidor",
        "Not available on this server",
    ),
    ("Datos sin actualizar: {error}", "Data not updated: {error}"),
    (
        "Sin datos del servidor: {error}",
        "No data from the server: {error}",
    ),
    ("Ordenar por esta columna", "Sort by this column"),
    ("Aún no hay muestras", "No samples yet"),
    ("hace {n} min", "{n} min ago"),
    ("{n} %", "{n}%"),
    // --- Sistema ---
    ("Sistema", "System"),
    ("Sesión", "Session"),
    ("Conexión", "Connection"),
    ("Nombre del servidor", "Server name"),
    ("Sistema operativo", "Operating system"),
    ("Versión del kernel", "Kernel version"),
    ("Procesador", "Processor"),
    ("Núcleos", "Cores"),
    ("Memoria", "Memory"),
    ("Encendido", "Uptime"),
    (
        "Arrancó (hora de este equipo)",
        "Booted (this computer's time)",
    ),
    ("Hora del servidor", "Server time"),
    ("Direcciones IP", "IP addresses"),
    ("Interfaz", "Interface"),
    ("Dirección", "Address"),
    ("Tipo", "Type"),
    ("Ámbito", "Scope"),
    // --- CPU y carga ---
    ("CPU y carga", "CPU and load"),
    ("Uso de CPU", "CPU usage"),
    ("Carga media", "Load average"),
    (
        "{uno} · {cinco} · {quince} (1, 5 y 15 min)",
        "{uno} · {cinco} · {quince} (1, 5 and 15 min)",
    ),
    ("Carga por núcleo", "Load per core"),
    ("Carga (1 min)", "Load (1 min)"),
    ("Uso por núcleo", "Usage per core"),
    ("y {n} más", "and {n} more"),
    (
        "Midiendo el uso de cada núcleo…",
        "Measuring the usage of each core…",
    ),
    (
        "El uso de cada núcleo no está disponible en este servidor",
        "The usage of each core is not available on this server",
    ),
    // --- Memoria ---
    ("En uso", "In use"),
    ("Caché que se puede liberar", "Cache that can be freed"),
    ("Libre", "Free"),
    ("Disponible", "Available"),
    ("Búferes y caché", "Buffers and cache"),
    ("Total", "Total"),
    ("Intercambio (swap)", "Swap"),
    ("Sin intercambio (swap)", "No swap"),
    // --- Discos ---
    ("Discos", "Disks"),
    ("Filtrar…", "Filter…"),
    (
        "Muestra solo los que lleven este texto en el punto de montaje, el dispositivo o el tipo",
        "Shows only those with this text in the mount point, the device or the type",
    ),
    ("Solo discos", "Disks only"),
    (
        "Oculta lo que no es un disco que se llene con el uso: tmpfs, overlay, squashfs, los de \
         solo lectura… (los que vigila la barra se ven siempre)",
        "Hides what is not a disk that fills up with use: tmpfs, overlay, squashfs, read-only \
         ones… (those the bar watches are always shown)",
    ),
    ("Montaje", "Mount"),
    ("Uso", "Usage"),
    ("Usado", "Used"),
    ("Dispositivo", "Device"),
    ("se vigila en la barra", "watched in the bar"),
    (
        "· {n} oculto(s) por el filtro",
        "· {n} hidden by the filter",
    ),
    // --- Red ---
    ("Red", "Net"),
    ("Todas las interfaces", "All interfaces"),
    (
        "También la de bucle local y las virtuales (contenedores, puentes…), que no cuentan en \
         el total de la barra",
        "Also the loopback and virtual ones (containers, bridges…), which do not count in the \
         bar's total",
    ),
    (
        "Total: ⬇ {bajada}  ⬆ {subida}",
        "Total: ⬇ {bajada}  ⬆ {subida}",
    ),
    ("Bajada", "Download"),
    ("Subida", "Upload"),
    ("Recibido", "Received"),
    ("Enviado", "Sent"),
    (
        "{n} oculta(s): bucle local y virtuales",
        "{n} hidden: loopback and virtual",
    ),
    // --- Usuarios ---
    ("Usuarios conectados", "Logged-in users"),
    (
        "El servidor no tiene ninguna sesión anotada (según who)",
        "The server has no recorded sessions (according to who)",
    ),
    ("Usuario", "User"),
    ("Terminal", "Terminal"),
    ("Desde", "Since"),
    ("Origen", "From"),
    (
        "Solo se muestran las {n} primeras",
        "Only the first {n} are shown",
    ),
    // --- Procesos ---
    ("Procesos", "Processes"),
    ("Más CPU", "Most CPU"),
    ("Más memoria", "Most memory"),
    ("% CPU", "% CPU"),
    ("% memoria", "% memory"),
    ("Orden", "Command"),
    (
        "Según ps: en Linux, la media desde que arrancó el proceso; con varios hilos puede pasar \
         de 100 %",
        "As reported by ps: on Linux, the average since the process started; with several \
         threads it can exceed 100%",
    ),
    ("Memoria residente (RSS)", "Resident memory (RSS)"),
    ("{n} procesos en total", "{n} processes in total"),
];
