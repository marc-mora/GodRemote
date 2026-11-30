//! (Véase `mod.rs`.) Aviso de versión nueva y ventana «Acerca de».

pub(super) const T: super::Table = &[
    // --- Motivos de un fallo de la consulta -----------------------------------
    (
        "no hay conexión con github.com",
        "no connection to github.com",
    ),
    (
        "el proxy de salida no dejó pasar la consulta",
        "the outbound proxy did not let the query through",
    ),
    (
        "certificado no válido: emitido por una autoridad desconocida (¿un proxy de la empresa que inspecciona HTTPS?)",
        "invalid certificate: issued by an unknown authority (a company proxy inspecting HTTPS?)",
    ),
    ("certificado no válido", "invalid certificate"),
    ("fallo en la negociación TLS", "TLS handshake failed"),
    (
        "github.com no contestó a tiempo",
        "github.com did not answer in time",
    ),
    (
        "github.com contestó algo inesperado",
        "github.com gave an unexpected answer",
    ),
    ("error desconocido", "unknown error"),
    ("respuesta vacía", "empty answer"),
    (
        "{error} (se han probado las autoridades de Mozilla y {n} del sistema)",
        "{error} (tried the Mozilla authorities and {n} from the system)",
    ),
    // --- Estado, en los ajustes y en «Acerca de» -------------------------------
    ("hoy a las {time}", "today at {time}"),
    ("ayer a las {time}", "yesterday at {time}"),
    ("mañana a las {time}", "tomorrow at {time}"),
    ("el {date} a las {time}", "on {date} at {time}"),
    (
        "Hay una versión nueva: {version} (tienes la {current})",
        "A new version is available: {version} (you have {current})",
    ),
    (
        "No se pudo comprobar: {reason}",
        "Could not check: {reason}",
    ),
    ("Detalle: {detail}", "Details: {detail}"),
    (
        "Último intento: {at} · el siguiente, {next}",
        "Last attempt: {at} · next one {next}",
    ),
    ("Último intento: {at}", "Last attempt: {at}"),
    (
        "Última comprobación correcta: {at}",
        "Last successful check: {at}",
    ),
    ("Última comprobación: {at}", "Last check: {at}"),
    (
        "Última comprobación: {at} — tienes una versión más nueva que la última publicada ({version})",
        "Last check: {at} — you have a newer version than the latest published one ({version})",
    ),
    (
        "Última comprobación: {at} — tienes la última versión ({version})",
        "Last check: {at} — you have the latest version ({version})",
    ),
    ("Aún no se ha comprobado.", "Not checked yet."),
    (
        "Comprobando si hay una versión nueva…",
        "Checking for a new version…",
    ),
    ("Abrir la página de descargas", "Open the downloads page"),
    (
        "Esta edición («SSH reforzada») no consulta por sí misma si hay versiones nuevas: no lleva TLS y no se conecta a nada que no le pidas. Tienes la {version}; las nuevas se publican en la página de descargas.",
        "This edition (hardened SSH) does not check for new versions on its own: it has no TLS and connects to nothing you do not ask for. You have {version}; new ones are published on the downloads page.",
    ),
    // --- Ajustes ----------------------------------------------------------------
    (
        "Pregunta a github.com cuál es la última versión publicada: al arrancar y con GodRemote abierto, como mucho una vez al día (si falla, lo reintenta a los 15 minutos, a la hora y luego cada 6 horas). No envía ningún dato: solo la petición, por el proxy de salida si lo hay",
        "Asks github.com for the latest published version: on startup and while GodRemote is open, at most once a day (if it fails, it retries after 15 minutes, after an hour and then every 6 hours). No data is sent: only the request, through the outbound proxy if there is one",
    ),
    ("Comprobar ahora", "Check now"),
    (
        "Pregunta ya a github.com, sin esperar a que toque (también con el aviso desactivado)",
        "Asks github.com right away, without waiting for the next check (even with the notice turned off)",
    ),
    // --- Ventana «Acerca de» ----------------------------------------------------
    ("ℹ Acerca de", "ℹ About"),
    (
        "Versión, licencia y buscar actualizaciones",
        "Version, license and check for updates",
    ),
    (
        "versión, licencia y buscar actualizaciones",
        "version, license and check for updates",
    ),
    ("Acerca de GodRemote", "About GodRemote"),
    ("Versión {version}", "Version {version}"),
    ("Gestor de conexiones remotas", "Remote connection manager"),
    ("Creado por", "Created by"),
    ("Licencia", "License"),
    (
        "{license} (software libre, GNU GPL versión 3 o posterior)",
        "{license} (free software, GNU GPL version 3 or later)",
    ),
    ("Página del proyecto", "Project page"),
    ("Descargas", "Downloads"),
    ("Actualizaciones", "Updates"),
    ("Buscar actualizaciones", "Check for updates"),
    (
        "Pregunta ya a github.com cuál es la última versión publicada (sin esperar a las 24 h). No descarga ni instala nada",
        "Asks github.com for the latest published version right away (without waiting for the 24 h). Nothing is downloaded or installed",
    ),
    ("Abre {url} en el navegador", "Opens {url} in the browser"),
];
