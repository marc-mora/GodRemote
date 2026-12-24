//! Utilidades de presentación.

use crate::i18n::tr;
use crate::model::{AuthMethod, Protocol, Session, TunnelKind};
use crate::{mark, trf};

/// Colores listos para marcar pestañas (el primero, para producción). El
/// nombre va sin traducir: se traduce al enseñarlo.
pub const TAB_COLORS: [(&str, u32); 7] = [
    (mark!("Rojo"), 0xd9453c),
    (mark!("Naranja"), 0xe08a2b),
    (mark!("Amarillo"), 0xd9b93c),
    (mark!("Verde"), 0x4fae5b),
    (mark!("Azul"), 0x3f8fd9),
    (mark!("Morado"), 0x9a63d6),
    (mark!("Gris"), 0x8c8c8c),
];

/// Elección del color con el que se marcan las pestañas: ninguno propio
/// (casilla sin marcar) o uno de los preparados o cualquier otro. Devuelve
/// `true` si ha cambiado.
pub fn tab_color_ui(ui: &mut egui::Ui, label: &str, color: &mut Option<crate::theme::Rgb>) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let mut own = color.is_some();
        if ui.checkbox(&mut own, label).changed() {
            *color = own.then_some(crate::theme::Rgb::hex(TAB_COLORS[0].1));
            changed = true;
        }
        if let Some(current) = color {
            for (name, value) in TAB_COLORS {
                let preset = crate::theme::Rgb::hex(value);
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
                ui.painter()
                    .rect_filled(rect.shrink(2.0), 3.0, preset.color32());
                if *current == preset {
                    ui.painter().rect_stroke(
                        rect.shrink(1.0),
                        3.0,
                        egui::Stroke::new(1.5, ui.visuals().strong_text_color()),
                        egui::StrokeKind::Inside,
                    );
                }
                if response.on_hover_text(tr(name)).clicked() {
                    *current = preset;
                    changed = true;
                }
            }
            changed |= ui
                .color_edit_button_srgb(&mut current.0)
                .on_hover_text(tr("Otro color"))
                .changed();
        }
    });
    changed
}

/// Un campo con un dato de los que tapa el modo presentación (véase
/// [`crate::mask`]). Con él puesto, mientras no se escribe en el campo sale
/// lo que diga `hide`; al pulsarlo sale el de verdad, que es el que se edita.
/// `look` le da su aspecto (el ancho, el ejemplo…).
pub fn masked_field(
    ui: &mut egui::Ui,
    text: &mut String,
    hide: impl FnOnce(&str) -> std::borrow::Cow<'_, str>,
    look: impl FnOnce(egui::TextEdit<'_>) -> egui::TextEdit<'_>,
) -> egui::Response {
    let id = ui.next_auto_id();
    masked_edit(ui, id, text, hide, |ui, text| {
        ui.add(look(egui::TextEdit::singleline(text)).id(id))
    })
}

/// Lo mismo, para un campo de varias líneas (una orden…).
pub fn masked_text(
    ui: &mut egui::Ui,
    text: &mut String,
    hide: impl FnOnce(&str) -> std::borrow::Cow<'_, str>,
    look: impl FnOnce(egui::TextEdit<'_>) -> egui::TextEdit<'_>,
) -> egui::Response {
    let id = ui.next_auto_id();
    masked_edit(ui, id, text, hide, |ui, text| {
        ui.add(look(egui::TextEdit::multiline(text)).id(id))
    })
}

/// Lo que hacen los dos: `show` pinta el campo `id` con el texto que se le da.
pub fn masked_edit(
    ui: &mut egui::Ui,
    id: egui::Id,
    text: &mut String,
    hide: impl FnOnce(&str) -> std::borrow::Cow<'_, str>,
    show: impl FnOnce(&mut egui::Ui, &mut String) -> egui::Response,
) -> egui::Response {
    if !crate::mask::on() || ui.memory(|m| m.has_focus(id)) {
        return show(ui, text);
    }
    let mut hidden = hide(text).into_owned();
    // (Sin nada que tapar es un campo como los demás.)
    if hidden == *text {
        return show(ui, text);
    }
    let length = hidden.chars().count();
    let response = show(ui, &mut hidden);
    if ui.memory(|m| m.has_focus(id))
        && let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id)
    {
        // En Linux, el botón central pega en el campo sin estar en él: lo pegado,
        // que ha caído en el tapado, se añade al de verdad.
        let pasted = hidden.chars().count().saturating_sub(length);
        if let Some(cursor) = state.cursor.char_range() {
            let from = cursor.primary.index.0.saturating_sub(pasted);
            text.extend(hidden.chars().skip(from).take(pasted));
        }
        // Al pulsarlo, egui ya se ha guardado lo que enseñaba, para deshacer: si
        // no se olvida, Ctrl+Z acabaría poniendo el tapado en lugar del nombre.
        state.clear_undoer();
        // Y el cursor se ha quedado donde se ha pulsado en el tapado, que en el de
        // verdad puede ser la mitad del nombre: va al final. Sin seguir el
        // arrastre, que al tardar en soltar lo seleccionaría todo.
        let end = egui::text::CCursor::new(text.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        if response.is_pointer_button_down_on() {
            ui.ctx().stop_dragging();
        }
        state.store(ui.ctx(), id);
    }
    response
}

/// El campo con la ruta de una carpeta, que ocupa todo el ancho (una ruta
/// lleva dentro el nombre del usuario: `/home/ana`).
pub fn path_field(ui: &mut egui::Ui, path: &mut String) -> egui::Response {
    let width = ui.available_width();
    masked_field(ui, path, crate::mask::names, |field| {
        field.desired_width(width)
    })
}

/// La leyenda de un campo de texto: sale al pasar el ratón, pero no mientras
/// se escribe en él, que taparía lo que se está buscando.
pub fn hover_unless_typing(field: egui::Response, text: &str) -> egui::Response {
    if field.has_focus() {
        field
    } else {
        field.on_hover_text(text)
    }
}

/// Un porcentaje sin decimales, como se escribe en el idioma en uso
/// («37 %» en español, «37%» en inglés).
pub fn percent(value: f32) -> String {
    trf!("{n} %", n = format!("{value:.0}"))
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Formatea segundos Unix como `AAAA-MM-DD HH:MM` en la hora local.
pub fn format_time(secs: i64) -> String {
    format_time_with_offset(secs, local_offset(secs))
}

/// Desfase de la zona horaria local (segundos al este de UTC) en ese
/// instante; tiene en cuenta el horario de verano de esa fecha.
fn local_offset(secs: i64) -> i64 {
    use chrono::{Offset, TimeZone};
    chrono::Local
        .timestamp_opt(secs, 0)
        .single()
        .map(|dt| dt.offset().fix().local_minus_utc() as i64)
        .unwrap_or(0)
}

/// Formatea segundos Unix aplicando un desfase fijo respecto a UTC.
pub fn format_time_with_offset(secs: i64, offset_secs: i64) -> String {
    let secs = secs + offset_secs;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Algoritmo de fecha civil (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Un salto (bastión) pedido en la orden `ssh` pegada, con `-J` o con
/// `-o ProxyJump=`. Todavía no es un equipo del árbol: hay que buscarlo
/// ([`Quick::resolve_jump`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jump {
    pub user: String,
    pub host: String,
    pub port: u16,
}

impl Jump {
    /// Cómo se escribe, para enseñarlo (`ana@bastion:2222`).
    pub fn target(&self) -> String {
        let user = if self.user.is_empty() {
            String::new()
        } else {
            format!("{}@", self.user)
        };
        format!("{user}{}:{}", self.host, self.port)
    }
}

/// Lo que la conexión rápida ha entendido: la ficha lista para conectar, el
/// salto que pedía la orden pegada (si lo pedía) y lo que no se ha
/// entendido y se ha pasado por alto.
#[derive(Debug, Clone)]
pub struct Quick {
    pub session: Session,
    pub jump: Option<Jump>,
    /// Avisos para el usuario: lo que se ha ignorado y por qué.
    pub warnings: Vec<String>,
}

impl Quick {
    /// Busca en el árbol el equipo que sirve de salto. Si no hay ninguno
    /// que valga, se dice y se conecta sin salto (nunca se inventa uno).
    pub fn resolve_jump(&mut self, tree: &crate::model::Tree) {
        let Some(jump) = self.jump.take() else {
            return;
        };
        match find_jump(tree, &jump) {
            Some(id) => self.session.jumps = vec![id],
            None => self.warnings.push(trf!(
                "No hay ningún equipo SSH del árbol que sea «{salto}»: se conecta sin salto \
                 (añádelo como salto en la ficha del equipo)",
                salto = jump.target()
            )),
        }
    }
}

/// El equipo del árbol que encaja con un salto de la orden pegada: mismo
/// host y mismo puerto, y el mismo usuario si la orden lo decía.
fn find_jump(tree: &crate::model::Tree, jump: &Jump) -> Option<uuid::Uuid> {
    let matches = |s: &Session| {
        s.protocol.is_ssh()
            && s.host.eq_ignore_ascii_case(&jump.host)
            && s.port == jump.port
            && (jump.user.is_empty() || s.username == jump.user)
    };
    tree.session_paths()
        .into_iter()
        .find(|(id, _)| tree.session(*id).is_some_and(matches))
        .map(|(id, _)| id)
}

/// Interpreta la caja de conexión rápida: `usuario@host[:puerto]` o una
/// orden `ssh` pegada entera (`ssh -p 2222 -i ~/.ssh/clave ana@host`).
///
/// La orden pegada **nunca se ejecuta**: solo se lee. Lo que no se entiende
/// se pasa por alto y se dice en [`Quick::warnings`], en lugar de fallar o,
/// peor, de conectar a otro sitio.
pub fn parse_quick_connect(input: &str, protocol: Protocol) -> Result<Quick, String> {
    let input = input.trim();
    if is_ssh_command(input) {
        parse_ssh_command(input, protocol)
    } else {
        Ok(Quick {
            session: session_for(parse_target(input, protocol)?, protocol)?,
            jump: None,
            warnings: vec![],
        })
    }
}

/// `usuario@host[:puerto]` (lo que se escribe a mano en la caja).
fn parse_target(input: &str, protocol: Protocol) -> Result<(String, String, u16), String> {
    let input = input.trim();
    // `ssh://usuario@host:puerto/ruta` también vale: es como lo copia
    // alguna herramienta.
    let input = match input
        .strip_prefix("ssh://")
        .or_else(|| input.strip_prefix("sftp://"))
    {
        Some(rest) => rest.split('/').next().unwrap_or(""),
        None => input,
    };
    let (user, rest) = match input.rsplit_once('@') {
        Some((u, r)) => (u.trim(), r.trim()),
        None => ("", input),
    };
    if rest.is_empty() {
        return Err(tr("Escribe usuario@host[:puerto]").into());
    }
    let (host, port) = if let Some(stripped) = rest.strip_prefix('[') {
        // [IPv6]:puerto
        let (h, tail) = stripped
            .split_once(']')
            .ok_or(tr("Dirección IPv6 mal formada"))?;
        let port = match tail.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| tr("Puerto no válido"))?,
            None => protocol.default_port(),
        };
        (h.to_string(), port)
    } else {
        match rest.rsplit_once(':') {
            // Un solo ':' => host:puerto; varios => IPv6 sin corchetes.
            Some((h, p)) if !h.contains(':') => (
                h.to_string(),
                p.parse::<u16>().map_err(|_| tr("Puerto no válido"))?,
            ),
            _ => (rest.to_string(), protocol.default_port()),
        }
    };
    Ok((user.to_string(), host, port))
}

/// Comprueba lo que haga falta y arma la ficha.
fn session_for(
    (user, host, port): (String, String, u16),
    protocol: Protocol,
) -> Result<Session, String> {
    if host.is_empty() || port == 0 {
        return Err(tr("Host o puerto no válidos").into());
    }
    if protocol == Protocol::Serial {
        return Err(tr("La conexión rápida no admite el puerto serie").into());
    }
    if user.is_empty() && protocol.is_ssh() {
        return Err(tr("Falta el usuario: usuario@host").into());
    }
    Ok(Session {
        name: String::new(),
        protocol,
        host,
        port,
        username: user,
        auth: AuthMethod::Password,
        ..Default::default()
    })
}

/// El mismo destino con el usuario indicado, para las líneas de una lista
/// pegada que no lo traen (véase [`super::hosts_bulk`]). Solo tiene sentido
/// con un destino al que le falta el usuario.
pub(super) fn with_user(target: &str, user: &str) -> String {
    let target = target.trim();
    if is_ssh_command(target) {
        // Una opción más al final de la orden, como `ssh host -l ana`.
        format!("{target} -l {}", quote(user))
    } else {
        format!("{user}@{target}")
    }
}

/// Lo que se ha pegado es una orden `ssh` (empieza por el programa `ssh` y
/// lleva algo más detrás).
pub(super) fn is_ssh_command(input: &str) -> bool {
    let Some(first) = input.split_whitespace().next() else {
        return false;
    };
    if first.len() == input.trim().len() {
        // Solo el programa: no hay destino que sacar.
        return false;
    }
    let name = first
        .trim_matches(['"', '\''])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("");
    name == "ssh" || name == "ssh.exe"
}

/// Caracteres que en una shell harían algo (encadenar órdenes, redirigir,
/// sustituir, comentar). La orden pegada no se ejecuta nunca, así que en
/// cuanto aparece uno fuera de comillas se deja de leer y se avisa.
const SHELL_CHARS: [char; 11] = [';', '&', '|', '<', '>', '`', '(', ')', '$', '\n', '\r'];

/// Parte la orden en palabras como lo haría una shell con las comillas y la
/// barra invertida, pero **sin** sustituir nada. Devuelve las palabras; si
/// ha habido que cortar, el carácter que lo cortó; y si se han quedado unas
/// comillas sin cerrar.
fn tokenize(input: &str) -> (Vec<String>, Option<char>, bool) {
    let mut words = vec![];
    let mut word = String::new();
    let mut started = false;
    let mut chars = input.chars().peekable();
    let mut cut = None;
    let mut unclosed = false;
    while let Some(c) = chars.next() {
        match c {
            _ if c.is_whitespace() && c != '\n' && c != '\r' => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            '\'' => {
                started = true;
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == '\'' {
                        closed = true;
                        break;
                    }
                    word.push(c);
                }
                unclosed |= !closed;
            }
            '"' => {
                started = true;
                let mut closed = false;
                while let Some(c) = chars.next() {
                    match c {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => {
                            if let Some(next) = chars.next() {
                                word.push(next);
                            }
                        }
                        _ => word.push(c),
                    }
                }
                unclosed |= !closed;
            }
            '\\' => {
                started = true;
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            }
            // Un comentario: lo de ahí en adelante no es de la orden.
            '#' if !started => {
                cut = Some('#');
                break;
            }
            _ if SHELL_CHARS.contains(&c) => {
                cut = Some(c);
                break;
            }
            _ => {
                started = true;
                word.push(c);
            }
        }
    }
    if started {
        words.push(word);
    }
    (words, cut, unclosed)
}

/// Opciones de `ssh` que llevan un valor y que GodRemote no usa: hay que
/// saltárselas con su valor para no tomarlo por el destino.
const IGNORED_WITH_VALUE: [char; 17] = [
    'B', 'b', 'c', 'D', 'E', 'e', 'F', 'I', 'L', 'm', 'O', 'P', 'Q', 'R', 'S', 'W', 'w',
];

/// Opciones de `ssh` sin valor que no cambian a dónde se conecta.
const IGNORED_FLAGS: [char; 22] = [
    '4', '6', 'A', 'a', 'C', 'f', 'G', 'g', 'K', 'k', 'M', 'N', 'n', 'q', 's', 'T', 't', 'V', 'v',
    'X', 'x', 'Y',
];

/// Una palabra puede ser el destino: ni una ruta ni algo con pinta de
/// valor de otra opción.
fn looks_like_destination(word: &str) -> bool {
    if word.is_empty() || word.starts_with(['/', '.', '~', '-']) {
        return false;
    }
    let host = word.rsplit('@').next().unwrap_or("");
    let host = host.trim_start_matches('[');
    !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._:[]".contains(c))
}

/// Lo que se saca de una orden `ssh` pegada.
struct Parsed {
    destination: Option<String>,
    user: Option<String>,
    port: Option<u16>,
    key: Option<String>,
    jump: Option<String>,
    warnings: Vec<String>,
}

impl Parsed {
    /// Guarda un valor que solo puede darse una vez. Si ya estaba y era
    /// otro, se queda el primero y se dice (así no se conecta a un sitio
    /// distinto del que se lee arriba en la orden).
    fn keep(slot: &mut Option<String>, option: &str, value: &str, warnings: &mut Vec<String>) {
        match slot {
            Some(old) if old != value => warnings.push(trf!(
                "{opcion} aparece más de una vez: se usa «{valor}» y se pasa por alto «{otro}»",
                opcion = option,
                valor = old.clone(),
                otro = value
            )),
            Some(_) => {}
            None => *slot = Some(value.to_string()),
        }
    }
}

fn parse_ssh_command(input: &str, protocol: Protocol) -> Result<Quick, String> {
    let (words, cut, unclosed) = tokenize(input);
    let mut out = Parsed {
        destination: None,
        user: None,
        port: None,
        key: None,
        jump: None,
        warnings: vec![],
    };
    if let Some(c) = cut {
        out.warnings.push(trf!(
            "Se ha pasado por alto lo que venía tras «{caracter}»: la orden solo se lee, nunca \
             se ejecuta",
            caracter = c.to_string()
        ));
    }
    if unclosed {
        out.warnings
            .push(tr("Faltan comillas de cierre en la orden").into());
    }
    let mut port_text: Option<String> = None;
    let mut only_arguments = false;
    let mut extra: Vec<String> = vec![];
    let mut next = 1;
    while next < words.len() {
        let word = words[next].clone();
        next += 1;
        if word == "--" && !only_arguments {
            only_arguments = true;
            continue;
        }
        if only_arguments || !word.starts_with('-') || word.len() < 2 {
            match &out.destination {
                None if looks_like_destination(&word) => out.destination = Some(word),
                None => out.warnings.push(trf!(
                    "«{palabra}» no parece un equipo: se ha pasado por alto",
                    palabra = word
                )),
                Some(_) => extra.push(word),
            }
            continue;
        }
        if word.starts_with("--") {
            out.warnings.push(trf!(
                "No se entiende la opción «{opcion}»: se ha pasado por alto",
                opcion = word
            ));
            continue;
        }
        // Las cortas se pueden juntar (`-tv`, `-vvv`, `-p2222`).
        let letters: Vec<char> = word[1..].chars().collect();
        let mut at = 0;
        while at < letters.len() {
            let letter = letters[at];
            at += 1;
            let wanted = matches!(letter, 'p' | 'l' | 'i' | 'J' | 'o')
                || IGNORED_WITH_VALUE.contains(&letter);
            // El valor va pegado (`-p2222`) o es la palabra siguiente.
            let value = match wanted {
                false => None,
                true if at < letters.len() => {
                    let tail: String = letters[at..].iter().collect();
                    at = letters.len();
                    Some(tail)
                }
                true if next < words.len() => {
                    next += 1;
                    Some(words[next - 1].clone())
                }
                true => None,
            };
            if wanted && value.is_none() {
                out.warnings.push(trf!(
                    "A «-{opcion}» le falta su valor: se ha pasado por alto",
                    opcion = letter.to_string()
                ));
                continue;
            }
            match letter {
                'p' | 'l' | 'i' | 'J' => {
                    let name = format!("-{letter}");
                    let slot = match letter {
                        'p' => &mut port_text,
                        'l' => &mut out.user,
                        'i' => &mut out.key,
                        _ => &mut out.jump,
                    };
                    Parsed::keep(slot, &name, &value.unwrap_or_default(), &mut out.warnings);
                }
                'o' => parse_option(&value.unwrap_or_default(), &mut out, &mut port_text),
                _ if wanted || IGNORED_FLAGS.contains(&letter) => {}
                _ => {
                    out.warnings.push(trf!(
                        "No se entiende la opción «-{opcion}»: se ha pasado por alto",
                        opcion = letter.to_string()
                    ));
                    // Lo que llevara pegado tampoco es un equipo.
                    at = letters.len();
                }
            }
        }
    }
    if !extra.is_empty() {
        out.warnings.push(trf!(
            "No se ejecuta ninguna orden en el equipo: se ha pasado por alto «{orden}»",
            orden = extra.join(" ")
        ));
    }
    if let Some(text) = port_text {
        match text.parse::<u16>() {
            Ok(port) if port > 0 => out.port = Some(port),
            _ => out.warnings.push(trf!(
                "«{puerto}» no es un puerto válido: se usa el de siempre",
                puerto = text
            )),
        }
    }
    build(out, protocol)
}

/// Una opción de `-o Clave=valor` (o `-o "Clave valor"`, como también la
/// admite OpenSSH). Las que no se entienden se pasan por alto diciéndolo.
fn parse_option(text: &str, out: &mut Parsed, port_text: &mut Option<String>) {
    let (key, value) = match text.split_once('=') {
        Some((k, v)) => (k.trim(), v.trim()),
        None => match text.split_once(char::is_whitespace) {
            Some((k, v)) => (k.trim(), v.trim()),
            None => (text.trim(), ""),
        },
    };
    if value.is_empty() {
        out.warnings.push(trf!(
            "No se entiende «-o {opcion}»: se ha pasado por alto",
            opcion = text.to_string()
        ));
        return;
    }
    let slot = match key.to_ascii_lowercase().as_str() {
        "port" => port_text,
        "user" => &mut out.user,
        "identityfile" => &mut out.key,
        "proxyjump" => &mut out.jump,
        _ => {
            out.warnings.push(trf!(
                "No se usa la opción «{opcion}» de la orden: se ha pasado por alto",
                opcion = key.to_string()
            ));
            return;
        }
    };
    let name = format!("-o {key}");
    Parsed::keep(slot, &name, value, &mut out.warnings);
}

/// Arma la ficha con lo entendido de la orden.
fn build(out: Parsed, protocol: Protocol) -> Result<Quick, String> {
    let Parsed {
        destination,
        user,
        port,
        key,
        jump,
        mut warnings,
    } = out;
    let destination = destination.ok_or_else(|| tr("La orden no dice a qué equipo conectar"))?;
    let (mut target_user, host, target_port) = parse_target(&destination, protocol)?;
    // El usuario del destino manda sobre el de `-l` o `-o User=`, como en
    // OpenSSH; si no coinciden, se dice.
    if let Some(user) = user {
        if target_user.is_empty() {
            target_user = user;
        } else if target_user != user {
            warnings.push(trf!(
                "El usuario del equipo («{destino}») manda sobre el de la opción («{opcion}»)",
                destino = target_user.clone(),
                opcion = user
            ));
        }
    }
    // Un puerto en el destino (`host:2222`) y otro en `-p`: manda `-p`.
    let port = port.unwrap_or(target_port);
    let mut session = session_for((target_user, host, port), protocol)?;
    if let Some(key) = key {
        session.auth = AuthMethod::Key;
        session.key_path = key;
    }
    let jump = match jump {
        Some(text) if text.eq_ignore_ascii_case("none") => None,
        // Varios saltos encadenados: solo se usa el primero.
        Some(text) => {
            let mut hops = text.split(',').filter(|h| !h.trim().is_empty());
            let first = hops.next().unwrap_or("").trim().to_string();
            if hops.next().is_some() {
                warnings.push(tr("De los saltos encadenados solo se usa el primero").into());
            }
            match parse_target(&first, Protocol::Ssh) {
                Ok((user, host, port)) if !host.is_empty() => Some(Jump { user, host, port }),
                _ => {
                    warnings.push(trf!(
                        "No se entiende el salto «{salto}»: se ha pasado por alto",
                        salto = first
                    ));
                    None
                }
            }
        }
        None => None,
    };
    Ok(Quick {
        session,
        jump,
        warnings,
    })
}

// ----------------------------------------------------------------------
// Lo contrario: un equipo del árbol escrito como orden `ssh`
// ----------------------------------------------------------------------

/// Un equipo del árbol escrito como orden `ssh`, para dejarla en el
/// portapapeles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshCommand {
    /// La orden, lista para copiar (`ssh -p 2222 -i ~/.ssh/clave ana@host`).
    pub text: String,
    /// Lo que la orden no lleva y hay que decir (la contraseña, las órdenes
    /// al conectar, el proxy de salida…).
    pub notes: Vec<String>,
}

/// Una palabra de la orden: entre comillas simples si lleva algo que una
/// shell interpretaría. Los caracteres de control se quitan: la orden es
/// una sola línea que se enseña y se copia (GodRemote no ejecuta nada).
fn quote(word: &str) -> String {
    let word: String = word.chars().filter(|c| !c.is_control()).collect();
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:@=,+~[]".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// Cómo se escribe un salto en `-J`: `[usuario@]host[:puerto]` (igual que
/// lo lee [`parse_target`], para que al pegarlo se encuentre el mismo
/// equipo del árbol).
fn hop_target(hop: &Session) -> String {
    let user = if hop.username.trim().is_empty() {
        String::new()
    } else {
        format!("{}@", hop.username.trim())
    };
    let host = bracket(hop.host.trim());
    if hop.port == Protocol::Ssh.default_port() {
        format!("{user}{host}")
    } else {
        format!("{user}{host}:{}", hop.port)
    }
}

/// Una dirección IPv6 va entre corchetes para que su `:` no se tome por el
/// del puerto.
fn bracket(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

/// Escribe un equipo del árbol como la orden `ssh` que llevaría al mismo
/// sitio: es lo contrario de [`parse_quick_connect`], así que lo que sale de
/// aquí, pegado allí, vuelve a dar el mismo equipo.
///
/// Nunca lleva la contraseña ni nada del baúl (solo la **ruta** de la clave,
/// que es una ruta); lo que no cabe en una orden `ssh` se dice en
/// [`SshCommand::notes`] en vez de copiar algo que engañe.
pub fn ssh_command(session: &Session, tree: &crate::model::Tree) -> Result<SshCommand, String> {
    if !session.protocol.is_ssh() {
        return Err(trf!(
            "Un equipo de {protocolo} no se puede escribir como una orden ssh: solo los de SSH y \
             SFTP",
            protocolo = tr(session.protocol.label())
        ));
    }
    let host = session.host.trim();
    if host.is_empty() {
        return Err(tr("El equipo no tiene host: no hay orden que escribir").into());
    }
    let mut notes = vec![];
    let mut words = vec!["ssh".to_string()];
    if session.port != session.protocol.default_port() {
        words.push("-p".into());
        words.push(session.port.to_string());
    }
    if session.auth == AuthMethod::Key && !session.key_path.trim().is_empty() {
        words.push("-i".into());
        words.push(quote(session.key_path.trim()));
    }
    let mut old_algorithms = crate::old_algorithms::allowed(session);
    // Los saltos, en orden y con los que cada salto necesite a su vez.
    match tree.jump_path(session) {
        Ok(path) if !path.is_empty() => {
            old_algorithms |= path.iter().any(crate::old_algorithms::allowed);
            let hops: Vec<String> = path.iter().map(hop_target).collect();
            if hops.len() > 1 {
                notes.push(tr(
                    "Al volver a pegarla, de los saltos encadenados solo se recupera el primero.",
                )
                .into());
            }
            words.push("-J".into());
            words.push(quote(&hops.join(",")));
        }
        Ok(_) => {}
        Err(e) => notes.push(trf!("Los saltos no van en la orden: {motivo}", motivo = e)),
    }
    if session.agent_forwarding {
        words.push("-A".into());
    }
    if session.x11_forwarding {
        words.push("-X".into());
    }
    for t in &session.tunnels {
        let listen = if t.listen_host.trim().is_empty() {
            t.listen_port.to_string()
        } else {
            format!("{}:{}", bracket(t.listen_host.trim()), t.listen_port)
        };
        let (option, value) = match t.kind {
            TunnelKind::Local => (
                "-L",
                format!(
                    "{listen}:{}:{}",
                    bracket(t.target_host.trim()),
                    t.target_port
                ),
            ),
            TunnelKind::Remote => (
                "-R",
                format!(
                    "{listen}:{}:{}",
                    bracket(t.target_host.trim()),
                    t.target_port
                ),
            ),
            TunnelKind::Dynamic => ("-D", listen),
        };
        words.push(option.into());
        words.push(quote(&value));
    }
    let user = session.username.trim();
    let target = if user.is_empty() {
        bracket(host)
    } else {
        format!("{user}@{}", bracket(host))
    };
    words.push(quote(&target));

    // Lo que la orden no puede llevar.
    if session.auth == AuthMethod::Password {
        notes.push(tr("La orden no lleva la contraseña: se pide al conectar.").into());
    }
    if session.credential.is_some() || session.keepass.is_some() || session.bitwarden.is_some() {
        notes.push(tr("Nada de lo guardado (baúl, KeePass, Bitwarden) va en la orden.").into());
    }
    if session.auth == AuthMethod::Key && session.key_path.trim().is_empty() {
        notes.push(
            tr("Su clave privada está pegada en el baúl, no en un fichero: la orden no la lleva.")
                .into(),
        );
    }
    if session.auth == AuthMethod::Agent {
        notes.push(tr("Se conectará con las claves del agente SSH, como hace la orden.").into());
    }
    if !session.on_connect.trim().is_empty() {
        notes.push(tr("Las órdenes que se envían al conectar no van en la orden.").into());
    }
    if old_algorithms {
        notes.push(tr("El permiso para los algoritmos SSH antiguos no va en la orden.").into());
    }
    if session.protocol == Protocol::Sftp {
        notes
            .push(tr("Es un equipo de SFTP: la orden abre un terminal SSH al mismo sitio.").into());
    }
    if crate::proxy::proxy_for(host, session.bypass_proxy).is_some() {
        notes.push(
            tr("Este equipo sale por el proxy de los ajustes; la orden conecta directamente.")
                .into(),
        );
    }
    Ok(SshCommand {
        text: words.join(" "),
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un campo tapado enseña el nombre de verdad al pulsarlo y lo que se edita
    /// es ese: ni pulsarlo, ni dejarlo, ni deshacer meten el tapado en el dato.
    #[test]
    fn a_hidden_field_edits_the_real_text() {
        use crate::ui::host_combo::tests::Screen;
        const NAME: &str = "zzcampo.example.net";
        crate::mask::presenting(|| {
            let mut screen = Screen::new(NAME.to_string(), |text, ui| {
                masked_field(ui, text, crate::mask::host, |field| field);
                ui.label("fuera");
            });
            let hidden = crate::mask::host(NAME).into_owned();
            assert_ne!(hidden, NAME);
            assert_eq!(screen.texts(), [hidden.as_str(), "fuera"]);
            screen.click(&hidden);
            assert_eq!(screen.texts(), [NAME, "fuera"]);
            screen.frame(vec![egui::Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }]);
            screen.settle();
            assert_eq!(screen.state, NAME);
            screen.key(egui::Key::End);
            screen.write(".x");
            assert_eq!(screen.state, format!("{NAME}.x"));
            screen.click("fuera");
            assert!(!screen.sees("zzcampo"));
            assert_eq!(screen.state, format!("{NAME}.x"));
        });
    }

    /// Al entrar en un campo tapado, lo que se teclea va detrás del dato de
    /// verdad, no donde cayera la pulsación en lo que se enseñaba.
    #[test]
    fn typing_in_a_hidden_field_goes_after_the_real_text() {
        use crate::ui::host_combo::tests::Screen;
        type Hide = fn(&str) -> std::borrow::Cow<'_, str>;
        const TAGS: &str = "zzetiqueta, producción";
        const HINT: &str = "Escribe aquí";
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        crate::mask::presenting(|| {
            let marker = crate::mask::tab(TAGS).into_owned();
            // Con un nombre inventado y sin enseñar nada.
            let ways: [(Hide, &str); 2] = [(crate::mask::tab, &marker), (|_| "".into(), HINT)];
            for (hide, shown) in ways {
                let field = move |text: &mut String, ui: &mut egui::Ui| {
                    ui.label("fuera");
                    masked_field(ui, text, hide, |field| field.hint_text(HINT));
                };
                let mut screen = Screen::new(TAGS.to_string(), field);
                screen.click(shown);
                assert_eq!(screen.texts(), ["fuera", TAGS]);
                screen.write(", bbdd");
                assert_eq!(screen.state, format!("{TAGS}, bbdd"));

                // Aunque se tarde en soltar el botón.
                let mut screen = Screen::new(TAGS.to_string(), field);
                let pos = screen.rect_of(shown).left_center() + egui::vec2(4.0, 0.0);
                screen.point(pos);
                screen.frame(vec![button(pos, true)]);
                screen.rest_on(pos);
                screen.frame(vec![button(pos, false)]);
                screen.write(", bbdd");
                assert_eq!(screen.state, format!("{TAGS}, bbdd"));

                // Y con el tabulador.
                let mut screen = Screen::new(TAGS.to_string(), field);
                screen.key(egui::Key::Tab);
                screen.write(", bbdd");
                assert_eq!(screen.state, format!("{TAGS}, bbdd"));
            }
            // Lo que no se tapa se edita donde se pulsa, como siempre.
            let mut screen = Screen::new("sin nombres".to_string(), |text, ui| {
                masked_field(ui, text, crate::mask::names, |field| field);
            });
            screen.click_at(screen.rect_of("sin nombres").left_center());
            screen.write("· ");
            assert_eq!(screen.state, "· sin nombres");
        });
    }

    /// Con el botón central se pega (en Linux) en un campo en el que no se
    /// estaba: lo pegado llega al dato de verdad, y lo tapado no.
    #[test]
    fn a_middle_click_pastes_into_the_real_text() {
        use crate::ui::host_combo::tests::Screen;
        const HINT: &str = "Escribe aquí";
        const NAME: &str = "zzpegado.example.net";
        crate::mask::presenting(|| {
            let hidden = crate::mask::host(NAME).into_owned();
            for (name, shown) in [("", HINT), (NAME, &hidden)] {
                let mut screen = Screen::new(name.to_string(), |text, ui| {
                    masked_field(ui, text, crate::mask::host, |field| field.hint_text(HINT));
                });
                let pos = screen.rect_of(shown).center();
                screen.point(pos);
                screen.frame(vec![
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Middle,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::MiddleClickPaste {
                        pos,
                        text: ".lan".into(),
                    },
                ]);
                screen.settle();
                assert_eq!(screen.state, format!("{name}.lan"));
                // Y se sigue escribiendo detrás.
                screen.write(".x");
                assert_eq!(screen.state, format!("{name}.lan.x"));
            }
        });
    }

    #[test]
    fn a_legend_waits_until_nobody_is_typing() {
        use crate::ui::host_combo::tests::Screen;
        let mut screen = Screen::new(String::new(), |text, ui| {
            let field = ui.add(egui::TextEdit::singleline(text).hint_text("Filtrar…"));
            hover_unless_typing(field, "La leyenda");
        });
        let field = screen.rect_of("Filtrar…").center();
        screen.rest_on(field);
        assert!(screen.sees("La leyenda"));
        screen.click_at(field);
        screen.write("correo");
        screen.rest_on(field);
        assert_eq!(screen.texts(), ["correo"]);
    }

    #[test]
    fn sizes() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(3 * 1024 * 1024), "3.0 MB");
    }

    #[test]
    fn times() {
        assert_eq!(format_time_with_offset(0, 0), "1970-01-01 00:00");
        assert_eq!(format_time_with_offset(951_782_400, 0), "2000-02-29 00:00");
        assert_eq!(
            format_time_with_offset(1_700_000_000, 0),
            "2023-11-14 22:13"
        );
        // Madrid en invierno (UTC+1) y en verano (UTC+2); cambio de día.
        assert_eq!(
            format_time_with_offset(1_700_000_000, 3600),
            "2023-11-14 23:13"
        );
        assert_eq!(
            format_time_with_offset(1_690_929_000, 7200),
            "2023-08-02 00:30"
        );
        assert_eq!(format_time_with_offset(0, -5 * 3600), "1969-12-31 19:00");
        // La hora local coincide con aplicar el desfase que da el sistema.
        let now = 1_700_000_000;
        assert_eq!(
            format_time(now),
            format_time_with_offset(now, local_offset(now))
        );
    }

    /// La ficha que sale de la caja, sin mirar los avisos.
    fn quick(input: &str, protocol: Protocol) -> Session {
        parse_quick_connect(input, protocol)
            .unwrap_or_else(|e| panic!("{input:?}: {e}"))
            .session
    }

    /// La ficha, el salto y los avisos de una orden pegada.
    fn ssh(input: &str) -> Quick {
        parse_quick_connect(input, Protocol::Ssh).unwrap_or_else(|e| panic!("{input:?}: {e}"))
    }

    #[test]
    fn quick_connect() {
        let s = quick("root@srv.example.org", Protocol::Ssh);
        assert_eq!(
            (s.username.as_str(), s.host.as_str(), s.port),
            ("root", "srv.example.org", 22)
        );
        let s = quick(" ana@10.0.0.1:2222 ", Protocol::Sftp);
        assert_eq!((s.host.as_str(), s.port), ("10.0.0.1", 2222));
        let s = quick("u@[fe80::1]:22022", Protocol::Ssh);
        assert_eq!((s.host.as_str(), s.port), ("fe80::1", 22022));
        let s = quick("u@fe80::1", Protocol::Ssh);
        assert_eq!((s.host.as_str(), s.port), ("fe80::1", 22));
        let s = quick("winsrv", Protocol::Rdp);
        assert_eq!((s.host.as_str(), s.port), ("winsrv", 3389));
        let s = quick("pc-oficina:5901", Protocol::Vnc);
        assert_eq!(
            (s.host.as_str(), s.port, s.protocol),
            ("pc-oficina", 5901, Protocol::Vnc)
        );
        let s = quick("switch", Protocol::Telnet);
        assert_eq!((s.host.as_str(), s.port), ("switch", 23));
        // `ssh://` como lo copian algunas herramientas.
        let s = quick("ssh://ana@equipo:2200/", Protocol::Ssh);
        assert_eq!(
            (s.username.as_str(), s.host.as_str(), s.port),
            ("ana", "equipo", 2200)
        );
        assert!(parse_quick_connect("COM3", Protocol::Serial).is_err());
        assert!(parse_quick_connect("host", Protocol::Ssh).is_err());
        assert!(parse_quick_connect("u@host:abc", Protocol::Ssh).is_err());
        assert!(parse_quick_connect("", Protocol::Ssh).is_err());
    }

    #[test]
    fn a_pasted_ssh_command_is_understood() {
        let q = ssh("ssh -p 2222 -i ~/.ssh/clave ana@host");
        assert!(q.warnings.is_empty(), "{:?}", q.warnings);
        assert_eq!(
            (
                q.session.username.as_str(),
                q.session.host.as_str(),
                q.session.port
            ),
            ("ana", "host", 2222)
        );
        assert_eq!(q.session.auth, AuthMethod::Key);
        assert_eq!(q.session.key_path, "~/.ssh/clave");
        assert_eq!(q.jump, None);
        // El valor pegado a la opción, y las banderas sin valor.
        let q = ssh("ssh -4 -tt -p2222 -i/tmp/k -l ana host");
        assert!(q.warnings.is_empty(), "{:?}", q.warnings);
        assert_eq!(
            (
                q.session.username.as_str(),
                q.session.host.as_str(),
                q.session.port
            ),
            ("ana", "host", 2222)
        );
        assert_eq!(q.session.key_path, "/tmp/k");
        // Las opciones largas de `-o`, con y sin `=`.
        let q = ssh("ssh -o Port=2022 -o User=ana -o IdentityFile=~/k host");
        assert!(q.warnings.is_empty(), "{:?}", q.warnings);
        assert_eq!(
            (
                q.session.username.as_str(),
                q.session.port,
                q.session.key_path.as_str()
            ),
            ("ana", 2022, "~/k")
        );
        let q = ssh("ssh -o \"User ana\" host");
        assert_eq!(q.session.username, "ana");
        // Mayúsculas y minúsculas de la clave de `-o`, como en OpenSSH.
        let q = ssh("ssh -o port=2022 -o user=ana host");
        assert_eq!((q.session.username.as_str(), q.session.port), ("ana", 2022));
        // Con la ruta del programa delante, y con el destino antes de las
        // opciones.
        let q = ssh("/usr/bin/ssh ana@host -p 2222");
        assert_eq!((q.session.host.as_str(), q.session.port), ("host", 2222));
        // IPv6 entre corchetes.
        let q = ssh("ssh -p 22022 ana@[fe80::1]");
        assert_eq!(
            (q.session.host.as_str(), q.session.port),
            ("fe80::1", 22022)
        );
        // Un terminador `--` y el destino detrás.
        let q = ssh("ssh -p 2222 -- ana@host");
        assert_eq!((q.session.host.as_str(), q.session.port), ("host", 2222));
    }

    #[test]
    fn a_pasted_ssh_command_keeps_the_protocol_of_the_button() {
        // El botón elige el protocolo; la orden solo dice a dónde.
        let q = parse_quick_connect("ssh -p 2222 ana@host", Protocol::Sftp).unwrap();
        assert_eq!(q.session.protocol, Protocol::Sftp);
        assert_eq!(q.session.port, 2222);
        // Sin puerto en la orden, el de ese protocolo.
        let q = parse_quick_connect("ssh ana@host", Protocol::Sftp).unwrap();
        assert_eq!(q.session.port, 22);
        // El puerto serie no se conecta así ni con una orden pegada.
        assert!(parse_quick_connect("ssh ana@host", Protocol::Serial).is_err());
    }

    #[test]
    fn the_jump_of_a_pasted_command_is_read_but_not_invented() {
        let q = ssh("ssh -J ana@bastion ana@host");
        assert_eq!(
            q.jump,
            Some(Jump {
                user: "ana".into(),
                host: "bastion".into(),
                port: 22
            })
        );
        assert_eq!(q.jump.as_ref().unwrap().target(), "ana@bastion:22");
        let q = ssh("ssh -o ProxyJump=bastion:2222 ana@host");
        assert_eq!(
            q.jump,
            Some(Jump {
                user: String::new(),
                host: "bastion".into(),
                port: 2222
            })
        );
        assert_eq!(q.jump.as_ref().unwrap().target(), "bastion:2222");
        // `none` es «sin salto».
        assert_eq!(ssh("ssh -J none ana@host").jump, None);
        // De varios saltos encadenados, solo el primero, y se dice.
        let q = ssh("ssh -J uno,dos ana@host");
        assert_eq!(q.jump.map(|j| j.host), Some("uno".into()));
        assert!(
            q.warnings
                .iter()
                .any(|w| w.contains("solo se usa el primero"))
        );

        // El salto es un equipo del árbol: se busca por host y puerto.
        let mut tree = crate::model::Tree::default();
        let bastion = Session {
            name: "bastión".into(),
            host: "bastion".into(),
            port: 22,
            username: "ana".into(),
            ..Default::default()
        };
        let id = bastion.id;
        tree.upsert_session(None, bastion);
        let mut q = ssh("ssh -J ana@bastion ana@host");
        q.resolve_jump(&tree);
        assert_eq!(q.session.jumps, vec![id]);
        assert!(q.warnings.is_empty(), "{:?}", q.warnings);
        // Si no hay ninguno que valga, se conecta sin salto y se dice (no
        // se inventa un equipo nuevo).
        let mut q = ssh("ssh -J ana@otro ana@host");
        q.resolve_jump(&tree);
        assert!(q.session.jumps.is_empty());
        assert_eq!(q.warnings.len(), 1, "{:?}", q.warnings);
        assert!(q.warnings[0].contains("ana@otro:22"), "{:?}", q.warnings);
        // Mismo host pero otro usuario: tampoco vale.
        let mut q = ssh("ssh -J otra@bastion ana@host");
        q.resolve_jump(&tree);
        assert!(q.session.jumps.is_empty());
        assert_eq!(q.warnings.len(), 1, "{:?}", q.warnings);
    }

    #[test]
    fn what_a_pasted_command_asks_and_is_not_used_is_said() {
        // Una opción que GodRemote no usa, con su valor.
        let q = ssh("ssh -F /etc/ssh/config -L 8080:localhost:80 ana@host");
        assert_eq!(q.session.host, "host");
        assert!(q.warnings.is_empty(), "{:?}", q.warnings);
        // Una opción desconocida.
        let q = ssh("ssh -Ñ ana@host");
        assert_eq!(q.session.host, "host");
        assert!(q.warnings.iter().any(|w| w.contains("No se entiende")));
        // Una opción larga.
        let q = ssh("ssh --raro ana@host");
        assert_eq!(q.session.host, "host");
        assert!(q.warnings.iter().any(|w| w.contains("--raro")));
        // Una opción de `-o` que no se usa.
        let q = ssh("ssh -o StrictHostKeyChecking=no ana@host");
        assert_eq!(q.session.host, "host");
        assert_eq!(q.warnings.len(), 1, "{:?}", q.warnings);
        assert!(q.warnings[0].contains("StrictHostKeyChecking"));
        // La orden que se iba a ejecutar en el equipo: no se ejecuta nada.
        let q = ssh("ssh ana@host sudo reboot");
        assert_eq!(q.session.host, "host");
        assert_eq!(q.warnings.len(), 1, "{:?}", q.warnings);
        assert!(q.warnings[0].contains("sudo reboot"), "{:?}", q.warnings);
        // A una opción le falta su valor.
        let q = ssh("ssh ana@host -p");
        assert_eq!(q.session.port, 22);
        assert!(q.warnings.iter().any(|w| w.contains("-p")));
        // Un puerto que no vale: el de siempre.
        let q = ssh("ssh -p setenta ana@host");
        assert_eq!(q.session.port, 22);
        assert!(q.warnings.iter().any(|w| w.contains("setenta")));
        let q = ssh("ssh -p 0 ana@host");
        assert_eq!(q.session.port, 22);
        assert!(!q.warnings.is_empty());
        let q = ssh("ssh -p 99999 ana@host");
        assert_eq!(q.session.port, 22);
        assert!(!q.warnings.is_empty());
        // Sin destino, no hay nada que hacer.
        assert!(parse_quick_connect("ssh -p 22 -v", Protocol::Ssh).is_err());
    }

    #[test]
    fn repeated_options_keep_the_first_and_say_so() {
        let q = ssh("ssh -p 2222 -p 3333 ana@host");
        assert_eq!(q.session.port, 2222);
        assert_eq!(q.warnings.len(), 1, "{:?}", q.warnings);
        assert!(q.warnings[0].contains("3333"), "{:?}", q.warnings);
        // Repetida con el mismo valor: no hay nada que decir.
        let q = ssh("ssh -p 2222 -p 2222 ana@host");
        assert!(q.warnings.is_empty(), "{:?}", q.warnings);
        // `-p` y `-o Port=` a la vez.
        let q = ssh("ssh -p 2222 -o Port=3333 ana@host");
        assert_eq!(q.session.port, 2222);
        assert_eq!(q.warnings.len(), 1, "{:?}", q.warnings);
        // El usuario del destino manda sobre el de `-l`, y se dice.
        let q = ssh("ssh -l otra ana@host");
        assert_eq!(q.session.username, "ana");
        assert_eq!(q.warnings.len(), 1, "{:?}", q.warnings);
        // Sin usuario en el destino, el de `-l`.
        let q = ssh("ssh -l ana host");
        assert_eq!(q.session.username, "ana");
        assert!(q.warnings.is_empty(), "{:?}", q.warnings);
        // Dos equipos: el primero, y del otro se avisa.
        let q = ssh("ssh ana@host otro.example.org");
        assert_eq!(q.session.host, "host");
        assert!(q.warnings[0].contains("otro.example.org"));
    }

    /// Nada de lo que se pega se ejecuta: ni encadenando órdenes, ni
    /// sustituyendo, ni redirigiendo. Y, sobre todo, nunca se conecta a un
    /// equipo distinto del que pone la orden.
    #[test]
    fn a_hostile_pasted_command_cannot_do_anything() {
        for (input, host) in [
            ("ssh ana@host; rm -rf /", "host"),
            ("ssh ana@host && curl malo.example", "host"),
            ("ssh ana@host | tee /tmp/x", "host"),
            ("ssh ana@host > /tmp/x", "host"),
            ("ssh ana@$(hostname)", "host"),
            ("ssh ana@`hostname`", "host"),
            ("ssh ana@host # otro@malo.example", "host"),
            ("ssh ana@host\nssh ana@malo.example", "host"),
        ] {
            // (Las dos de sustitución no dejan host: se comprueban aparte.)
            let parsed = parse_quick_connect(input, Protocol::Ssh);
            match parsed {
                Ok(q) => {
                    assert!(
                        !q.session.host.contains("malo") && !q.session.host.contains('$'),
                        "{input:?} → {}",
                        q.session.host
                    );
                    if q.session.host == host {
                        assert_eq!(q.session.username, "ana", "{input:?}");
                    }
                    assert!(!q.warnings.is_empty(), "{input:?}");
                }
                // Sin destino utilizable: se dice que no vale.
                Err(e) => assert!(!e.is_empty(), "{input:?}"),
            }
        }
        // Comillas: el contenido es texto, no opciones.
        let q = ssh("ssh -i \"/tmp/mi clave\" ana@host");
        assert_eq!(q.session.key_path, "/tmp/mi clave");
        assert_eq!(q.session.host, "host");
        let q = ssh("ssh -i '/tmp/clave rara' ana@host");
        assert_eq!(q.session.key_path, "/tmp/clave rara");
        let q = ssh("ssh -i /tmp/cla\\ ve ana@host");
        assert_eq!(q.session.key_path, "/tmp/cla ve");
        // Comillas sin cerrar: lo que hay dentro sigue siendo texto (aquí,
        // la ruta se come el equipo y no queda destino: se dice y no se
        // conecta a nada).
        let e = parse_quick_connect("ssh -i \"/tmp/clave ana@host", Protocol::Ssh).unwrap_err();
        assert!(!e.is_empty());
        let q = ssh("ssh \"ana@host");
        assert_eq!(q.session.host, "host");
        assert!(q.warnings.iter().any(|w| w.contains("comillas")));
        // Una ruta donde se esperaba un equipo no es un equipo.
        let q = ssh("ssh -v /tmp/algo ana@host");
        assert_eq!(q.session.host, "host");
        assert!(q.warnings.iter().any(|w| w.contains("/tmp/algo")));
        // Y lo que se pega sin ser una orden `ssh` sigue leyéndose como
        // `usuario@host`.
        let q = ssh("ana@sshd.example.org");
        assert_eq!(q.session.host, "sshd.example.org");
        assert!(q.warnings.is_empty());
    }

    #[test]
    fn the_words_of_a_command_are_split_like_a_shell_would() {
        assert_eq!(
            tokenize("ssh  ana@host "),
            (words(&["ssh", "ana@host"]), None, false)
        );
        assert_eq!(
            tokenize("ssh -i 'a b' c"),
            (words(&["ssh", "-i", "a b", "c"]), None, false)
        );
        assert_eq!(
            tokenize("ssh \"a\\\"b\""),
            (words(&["ssh", "a\"b"]), None, false)
        );
        // Se corta en el primer carácter de shell, y se dice en cuál.
        assert_eq!(
            tokenize("ssh host; id"),
            (words(&["ssh", "host"]), Some(';'), false)
        );
        assert_eq!(
            tokenize("ssh host $x"),
            (words(&["ssh", "host"]), Some('$'), false)
        );
        // Entre comillas no corta.
        assert_eq!(tokenize("ssh '$x;'"), (words(&["ssh", "$x;"]), None, false));
        // Una palabra vacía entre comillas existe.
        assert_eq!(tokenize("ssh ''"), (words(&["ssh", ""]), None, false));
        // Y unas comillas sin cerrar se notan.
        assert_eq!(tokenize("ssh 'a b"), (words(&["ssh", "a b"]), None, true));
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// Un equipo escrito como orden `ssh` y vuelto a leer: tiene que dar el
    /// mismo sitio, el mismo usuario, el mismo puerto, la misma clave y el
    /// mismo salto.
    #[test]
    fn a_host_copied_as_a_command_pastes_back_as_the_same_host() {
        let mut tree = crate::model::Tree::default();
        let bastion = Session {
            name: "bastión".into(),
            host: "bastion.example.org".into(),
            port: 2022,
            username: "ana".into(),
            ..Default::default()
        };
        let bastion_id = bastion.id;
        tree.upsert_session(None, bastion);

        let base = Session {
            protocol: Protocol::Ssh,
            host: "web-01".into(),
            port: 22,
            username: "ana".into(),
            ..Default::default()
        };
        let cases = vec![
            base.clone(),
            // Otro puerto.
            Session {
                port: 2222,
                ..base.clone()
            },
            // Con clave en un fichero, y con una ruta con espacios.
            Session {
                auth: AuthMethod::Key,
                key_path: "~/.ssh/clave".into(),
                ..base.clone()
            },
            Session {
                auth: AuthMethod::Key,
                key_path: "/tmp/mi clave".into(),
                port: 2222,
                ..base.clone()
            },
            // Con salto.
            Session {
                jumps: vec![bastion_id],
                ..base.clone()
            },
            // IPv6 y un usuario con punto.
            Session {
                host: "fe80::1".into(),
                username: "ana.perez".into(),
                port: 22022,
                ..base.clone()
            },
            // SFTP (la orden abre SSH al mismo sitio).
            Session {
                protocol: Protocol::Sftp,
                port: 2222,
                ..base.clone()
            },
            // Con túneles, reenvíos y órdenes al conectar: no cambian el
            // sitio al que se vuelve.
            Session {
                x11_forwarding: true,
                agent_forwarding: true,
                on_connect: "cd /var/log".into(),
                tunnels: vec![crate::model::Tunnel::default()],
                ..base.clone()
            },
        ];
        for session in cases {
            let command = ssh_command(&session, &tree).unwrap_or_else(|e| panic!("{e}"));
            let mut back = parse_quick_connect(&command.text, session.protocol)
                .unwrap_or_else(|e| panic!("{}: {e}", command.text));
            back.resolve_jump(&tree);
            assert!(
                back.warnings.is_empty(),
                "{}: {:?}",
                command.text,
                back.warnings
            );
            let got = &back.session;
            assert_eq!(
                (
                    got.protocol,
                    got.host.as_str(),
                    got.port,
                    got.username.as_str()
                ),
                (
                    session.protocol,
                    session.host.as_str(),
                    session.port,
                    session.username.as_str()
                ),
                "{}",
                command.text
            );
            assert_eq!(got.key_path, session.key_path, "{}", command.text);
            if session.auth == AuthMethod::Key && !session.key_path.is_empty() {
                assert_eq!(got.auth, AuthMethod::Key, "{}", command.text);
            }
            assert_eq!(got.jumps, session.jumps, "{}", command.text);
        }
    }

    #[test]
    fn a_command_says_what_it_cannot_carry() {
        let tree = crate::model::Tree::default();
        let password = Session {
            protocol: Protocol::Ssh,
            host: "web-01".into(),
            port: 22,
            username: "ana".into(),
            auth: AuthMethod::Password,
            ..Default::default()
        };
        let command = ssh_command(&password, &tree).unwrap();
        assert_eq!(command.text, "ssh ana@web-01");
        assert!(
            command.notes.iter().any(|n| n.contains("contraseña")),
            "{:?}",
            command.notes
        );
        // La contraseña, la passphrase y lo del baúl no salen nunca.
        assert!(!command.text.contains("contraseña"));

        // Una clave pegada en el baúl no es una ruta: se dice.
        let pasted = Session {
            auth: AuthMethod::Key,
            key_credential: Some(uuid::Uuid::new_v4()),
            ..password.clone()
        };
        let command = ssh_command(&pasted, &tree).unwrap();
        assert!(!command.text.contains("-i"), "{}", command.text);
        assert!(command.notes.iter().any(|n| n.contains("baúl")));

        // Ni va el permiso para los algoritmos antiguos: el suyo o el de un
        // salto.
        let says = |session: &Session, tree: &crate::model::Tree| {
            let command = ssh_command(session, tree).unwrap();
            command.notes.iter().any(|n| n.contains("antiguos"))
        };
        assert!(!says(&password, &tree));
        let switch = Session {
            old_algorithms: Some(true),
            ..password.clone()
        };
        assert!(says(&switch, &tree));
        let behind = Session {
            id: uuid::Uuid::new_v4(),
            jumps: vec![switch.id],
            ..password.clone()
        };
        let mut switches = crate::model::Tree::default();
        switches.upsert_session(None, switch);
        assert!(says(&behind, &switches));

        // Lo que no cabe en una orden ssh no se copia: se dice.
        for protocol in [
            Protocol::Rdp,
            Protocol::Vnc,
            Protocol::Telnet,
            Protocol::Serial,
        ] {
            let other = Session {
                protocol,
                ..password.clone()
            };
            assert!(ssh_command(&other, &tree).is_err(), "{protocol:?}");
        }
        // Sin host tampoco hay nada que copiar.
        let empty = Session {
            host: String::new(),
            ..password.clone()
        };
        assert!(ssh_command(&empty, &tree).is_err());
    }

    #[test]
    fn the_words_of_a_command_are_quoted_when_needed() {
        assert_eq!(quote("ana@host"), "ana@host");
        assert_eq!(quote("~/.ssh/id_ed25519"), "~/.ssh/id_ed25519");
        assert_eq!(quote("/tmp/mi clave"), "'/tmp/mi clave'");
        assert_eq!(quote("a'b"), r"'a'\''b'");
        // Un punto y coma no puede partir la orden, y los caracteres de
        // control (un salto de línea) se quitan.
        assert_eq!(quote("x;id"), "'x;id'");
        assert_eq!(quote("x\nid"), "xid");
        // Y lo entrecomillado se vuelve a leer tal cual.
        for word in ["/tmp/mi clave", "a'b", "x;id", "ñandú"] {
            let (back, cut, unclosed) = tokenize(&format!("ssh {}", quote(word)));
            assert_eq!(back, words(&["ssh", word]), "{word}");
            assert_eq!((cut, unclosed), (None, false), "{word}");
        }
    }
}
