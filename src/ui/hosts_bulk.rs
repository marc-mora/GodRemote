//! Crear varios equipos de golpe pegando una lista: un equipo por línea o
//! un CSV.
//!
//! Cada línea puede ser `usuario@host[:puerto]`, un host a secas, una orden
//! `ssh` entera (la lee el mismo analizador que la conexión rápida,
//! [`super::util::parse_quick_connect`]) o una fila de CSV con sus columnas.
//! Las líneas vacías y las que empiezan por `#` se saltan.
//!
//! Lo común a todos (carpeta, protocolo, usuario, autenticación, etiquetas y
//! color) se elige una vez en la ventana; si una línea trae lo suyo, manda la
//! línea. Antes de crear nada se enseña una **vista previa** con lo que
//! saldrá de cada línea, lo que no se ha entendido y los repetidos, y se
//! pueden quitar filas.
//!
//! La lista pegada es texto ajeno: se recorta, no se fía de los tamaños y
//! **nunca se ejecuta nada** (la orden `ssh` solo se lee).

use std::collections::HashMap;

use uuid::Uuid;

use crate::i18n::tr;
use crate::mask;
use crate::model::{AuthMethod, Protocol, Session, Tree};
use crate::trf;

use super::util;

/// Líneas que se leen de lo pegado como mucho (lo demás se dice y se deja).
const MAX_LINES: usize = 5_000;
/// Equipos que puede traer una lista como mucho.
const MAX_ROWS: usize = 500;
/// Caracteres que se leen de cada línea.
const MAX_LINE: usize = 1_000;
/// Caracteres que se leen de lo pegado (por si llega un fichero entero).
const MAX_TEXT: usize = 1_000_000;

const FIELD_WIDTH: f32 = 300.0;
/// Lo alto que puede llegar a ser el cuadro donde se pega la lista.
const PASTE_HEIGHT: f32 = 140.0;

// ----------------------------------------------------------------------
// Lo común a toda la lista
// ----------------------------------------------------------------------

/// Lo que se elige una vez en la ventana y se aplica a todos los equipos de
/// la lista.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Common {
    /// Carpeta donde se crean (`None`: la raíz).
    pub parent: Option<Uuid>,
    pub protocol: Protocol,
    /// Usuario para las líneas que no lo traigan.
    pub username: String,
    pub auth: AuthMethod,
    pub key_path: String,
    pub tags: Vec<String>,
    pub color: Option<crate::theme::Rgb>,
    /// Qué hacer con los repetidos: saltarlos o crearlos igual.
    pub skip_repeats: bool,
}

impl Default for Common {
    fn default() -> Self {
        Self {
            parent: None,
            protocol: Protocol::Ssh,
            username: String::new(),
            auth: AuthMethod::Password,
            key_path: String::new(),
            tags: vec![],
            color: None,
            skip_repeats: true,
        }
    }
}

// ----------------------------------------------------------------------
// Lo que se entiende de la lista
// ----------------------------------------------------------------------

/// Una línea de la lista, ya leída.
#[derive(Debug, Clone)]
pub(super) struct Row {
    /// Número de línea de lo pegado, para decir dónde está el problema.
    pub line: usize,
    /// La línea tal cual (recortada), para enseñarla.
    pub text: String,
    /// El equipo que se creará con ella, si se ha entendido.
    pub session: Option<Session>,
    /// Por qué no se ha entendido.
    pub error: Option<String>,
    /// Lo que se ha pasado por alto o conviene mirar.
    pub warnings: Vec<String>,
    /// Es repetido: de otra línea de la lista o de un equipo del árbol.
    pub repeat: Option<String>,
    /// Marcada para crear.
    pub create: bool,
}

impl Row {
    /// Lo que se creará con esta línea, para la vista previa.
    pub fn summary(&self) -> String {
        let Some(s) = &self.session else {
            return tr("No se crea nada").into();
        };
        // (Solo signos: cada trozo ya va traducido.) Con el modo
        // presentación, el nombre y el destino salen tapados; la lista que
        // se ha pegado, no: es lo que acaba de escribir el usuario (véase
        // `crate::mask`).
        let target = mask::target(&s.target()).into_owned();
        if s.name.trim().is_empty() {
            format!("{} · {}", tr(s.protocol.label()), target)
        } else {
            format!(
                "{} · {} · {}",
                mask::host(&s.name),
                tr(s.protocol.label()),
                target
            )
        }
    }
}

/// Todo lo que se ha entendido de la lista pegada.
#[derive(Debug, Clone, Default)]
pub(super) struct Parsed {
    pub rows: Vec<Row>,
    /// Avisos de la lista entera (la cabecera, las columnas que no se usan,
    /// las líneas de más).
    pub notes: Vec<String>,
}

impl Parsed {
    /// Cuántas filas se crearán.
    pub fn chosen(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.create && r.session.is_some())
            .count()
    }

    /// Cuántas líneas no se han entendido.
    pub fn failed(&self) -> usize {
        self.rows.iter().filter(|r| r.session.is_none()).count()
    }

    /// Cuántas filas están repetidas.
    pub fn repeated(&self) -> usize {
        self.rows.iter().filter(|r| r.repeat.is_some()).count()
    }

    /// Los equipos marcados, listos para colgar del árbol.
    pub fn chosen_sessions(&self) -> Vec<Session> {
        self.rows
            .iter()
            .filter(|r| r.create)
            .filter_map(|r| r.session.clone())
            .collect()
    }
}

// ----------------------------------------------------------------------
// Las columnas del CSV
// ----------------------------------------------------------------------

/// Columnas que se entienden en la cabecera de un CSV (en español o en
/// inglés; es texto de un fichero, así que no se traduce: se compara).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Host,
    User,
    Port,
    Tags,
    Protocol,
    Key,
    Notes,
}

/// Columnas que se suponen cuando el CSV no trae cabecera.
const DEFAULT_COLUMNS: [Column; 5] = [
    Column::Name,
    Column::Host,
    Column::User,
    Column::Port,
    Column::Tags,
];

fn column(name: &str) -> Option<Column> {
    let name = crate::palette::normalize(name.trim());
    Some(match name.as_str() {
        "nombre" | "name" | "alias" => Column::Name,
        "host" | "equipo" | "hostname" | "servidor" | "direccion" | "ip" | "address" => {
            Column::Host
        }
        "usuario" | "user" | "username" | "login" => Column::User,
        "puerto" | "port" => Column::Port,
        "etiqueta" | "etiquetas" | "tag" | "tags" => Column::Tags,
        "protocolo" | "protocol" => Column::Protocol,
        "clave" | "clave privada" | "key" | "identityfile" => Column::Key,
        "nota" | "notas" | "note" | "notes" | "comentario" | "comment" => Column::Notes,
        _ => return None,
    })
}

/// El protocolo que nombra una columna `protocolo` (en español o en inglés).
fn protocol_from(text: &str) -> Option<Protocol> {
    let name = crate::palette::normalize(text.trim());
    let protocol = match name.as_str() {
        "ssh" => Protocol::Ssh,
        "sftp" | "scp" => Protocol::Sftp,
        "rdp" => Protocol::Rdp,
        "vnc" => Protocol::Vnc,
        "telnet" => Protocol::Telnet,
        "serie" | "serial" => Protocol::Serial,
        "ftp" | "ftps" => Protocol::Ftp,
        _ => return None,
    };
    // En la edición reforzada no están todos.
    Protocol::ALL.contains(&protocol).then_some(protocol)
}

/// Lo que separa los campos de un CSV, si la línea parece traerlos: el que
/// más veces salga y, a igualdad, el tabulador antes que el punto y coma y
/// este antes que la coma (de ahí el orden de la lista: gana el último).
fn separator(line: &str) -> Option<char> {
    [',', ';', '\t']
        .into_iter()
        .map(|c| (c, line.matches(c).count()))
        .filter(|(_, count)| *count > 0)
        .max_by_key(|(_, count)| *count)
        .map(|(c, _)| c)
}

/// Parte una línea de CSV en campos: `separator` los separa y las comillas
/// dobles protegen lo que llevan dentro (`""` es una comilla).
fn fields(line: &str, separator: char) -> Vec<String> {
    let mut out = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            _ if c == separator && !quoted => out.push(std::mem::take(&mut field)),
            _ => field.push(c),
        }
    }
    out.push(field);
    out.iter().map(|f| f.trim().to_string()).collect()
}

/// `true` si esa línea es la cabecera de un CSV: dos columnas o más con
/// nombres que se entienden.
fn is_header(parts: &[String]) -> bool {
    parts.len() >= 2 && parts.iter().filter(|p| column(p).is_some()).count() >= 2
}

/// Un host de la lista: letras, números y los signos de un nombre o de una
/// dirección. Lo pegado es ajeno, así que lo que no lo parece no se crea.
fn looks_like_host(host: &str) -> bool {
    !host.is_empty()
        && host.chars().count() <= 255
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || "-._:[]%".contains(c))
}

/// Un usuario de la lista: una sola palabra, sin arrobas (una línea con dos
/// arrobas no es un destino, es un descuido).
fn looks_like_user(user: &str) -> bool {
    user.is_empty()
        || (user.chars().count() <= 64
            && !user.contains('@')
            && !user.chars().any(|c| c.is_whitespace() || c.is_control()))
}

// ----------------------------------------------------------------------
// El analizador
// ----------------------------------------------------------------------

/// Cómo se compara un equipo con otro para ver si está repetido: mismo
/// protocolo, mismo host, mismo puerto y mismo usuario (sin distinguir
/// mayúsculas). No se enseña ni se guarda.
fn repeat_key(s: &Session) -> String {
    format!(
        "{:?}|{}|{}|{}",
        s.protocol,
        s.host.to_lowercase(),
        s.port,
        s.username.to_lowercase()
    )
}

/// Lee la lista pegada y devuelve, línea por línea, lo que se creará.
pub(super) fn parse(text: &str, common: &Common, tree: &Tree) -> Parsed {
    let mut out = Parsed::default();
    // Texto ajeno: se acota antes de mirarlo.
    let text: String = text.chars().take(MAX_TEXT).collect();
    // El usuario común o, si no se ha escrito ninguno, el de la carpeta.
    let user = match common.username.trim() {
        "" => tree
            .inherited(common.parent)
            .username
            .map(|(_, user)| user)
            .unwrap_or_default(),
        written => written.to_string(),
    };

    let mut columns: Option<Vec<Option<Column>>> = None;
    let mut split: Option<char> = None;
    let mut unknown: Vec<String> = vec![];
    let mut cut_lines = false;
    let mut extra_columns = false;
    let mut first = true;

    for (index, raw) in text.lines().enumerate() {
        if index >= MAX_LINES {
            out.notes.push(trf!(
                "Solo se han leído las primeras {max} líneas de la lista.",
                max = MAX_LINES
            ));
            break;
        }
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let trimmed: String = match trimmed.chars().count() > MAX_LINE {
            true => {
                cut_lines = true;
                trimmed.chars().take(MAX_LINE).collect()
            }
            false => trimmed.to_string(),
        };
        // Una orden `ssh` nunca se parte en columnas (puede llevar comas).
        let command = util::is_ssh_command(&trimmed);
        if first && !command {
            first = false;
            if let Some(c) = separator(&trimmed) {
                split = Some(c);
                let parts = fields(&trimmed, c);
                if is_header(&parts) {
                    for part in &parts {
                        if column(part).is_none() && !part.is_empty() {
                            unknown.push(part.clone());
                        }
                    }
                    columns = Some(parts.iter().map(|p| column(p)).collect());
                    continue;
                }
            }
        }
        if out.rows.len() >= MAX_ROWS {
            out.notes.push(trf!(
                "Una lista trae {max} equipos como mucho: el resto se ha dejado fuera.",
                max = MAX_ROWS
            ));
            break;
        }
        let parts = match split {
            Some(c) if !command => fields(&trimmed, c),
            _ => vec![trimmed.clone()],
        };
        if let Some(columns) = &columns
            && parts.len() > columns.len()
        {
            extra_columns = true;
        }
        let row = row_for(
            line,
            &trimmed,
            &parts,
            columns.as_deref(),
            common,
            &user,
            tree,
        );
        out.rows.push(row);
    }

    if cut_lines {
        out.notes.push(trf!(
            "Alguna línea era larguísima: solo se han leído sus primeros {max} caracteres.",
            max = MAX_LINE
        ));
    }
    if !unknown.is_empty() {
        out.notes.push(trf!(
            "No se usan estas columnas de la cabecera: {columnas}.",
            columnas = unknown.join(", ")
        ));
    }
    if extra_columns {
        out.notes.push(
            tr("Alguna línea trae más columnas que la cabecera: las de más se pasan por alto.")
                .into(),
        );
    }
    if columns.is_none() && split.is_some() {
        out.notes.push(
            tr("El CSV no trae cabecera: se entiende nombre, host, usuario, puerto, etiquetas.")
                .into(),
        );
    }
    mark_repeats(&mut out, common.skip_repeats, tree);
    out
}

/// Marca los repetidos: los que ya están en el árbol y los que se repiten
/// dentro de la propia lista.
fn mark_repeats(out: &mut Parsed, skip: bool, tree: &Tree) {
    let mut known: HashMap<String, String> = HashMap::new();
    for (id, path) in tree.session_paths() {
        if let Some(s) = tree.session(id) {
            known.entry(repeat_key(s)).or_insert(path);
        }
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for row in &mut out.rows {
        let Some(session) = &row.session else {
            continue;
        };
        let key = repeat_key(session);
        if let Some(line) = seen.get(&key) {
            row.repeat = Some(trf!(
                "Repetido: lo mismo que la línea {linea}",
                linea = *line
            ));
        } else if let Some(path) = known.get(&key) {
            row.repeat = Some(trf!(
                "Ya está en el árbol: «{equipo}»",
                equipo = path.clone()
            ));
        } else {
            seen.insert(key, row.line);
            continue;
        }
        if skip {
            row.create = false;
        }
    }
}

/// Lee una línea (sus campos, si es un CSV) y arma el equipo que saldrá de
/// ella.
fn row_for(
    line: usize,
    text: &str,
    parts: &[String],
    columns: Option<&[Option<Column>]>,
    common: &Common,
    user: &str,
    tree: &Tree,
) -> Row {
    let mut row = Row {
        line,
        text: text.to_string(),
        session: None,
        error: None,
        warnings: vec![],
        repeat: None,
        create: true,
    };
    // El orden de las columnas: el de la cabecera o, sin ella, el supuesto.
    let order: Vec<Option<Column>> = match columns {
        Some(columns) if !columns.is_empty() => columns.to_vec(),
        _ => DEFAULT_COLUMNS.iter().copied().map(Some).collect(),
    };
    // El valor de una columna de esta línea.
    let value = |wanted: Column| -> String {
        order
            .iter()
            .position(|c| *c == Some(wanted))
            .and_then(|at| parts.get(at))
            .map(|v| v.trim().to_string())
            .unwrap_or_default()
    };
    // Una sola columna es siempre el destino: ni nombre ni nada más.
    let single = parts.iter().filter(|p| !p.trim().is_empty()).count() <= 1;
    let target = match single {
        true => parts
            .first()
            .map(|p| p.trim().to_string())
            .unwrap_or_default(),
        false => value(Column::Host),
    };
    if target.is_empty() {
        row.error = Some(tr("La línea no dice a qué equipo conectar").into());
        return row;
    }
    let protocol = match value(Column::Protocol) {
        text if text.is_empty() => common.protocol,
        text => match protocol_from(&text) {
            Some(p) => p,
            None => {
                row.warnings.push(trf!(
                    "No se entiende el protocolo «{protocolo}»: se usa el de la ventana",
                    protocolo = text
                ));
                common.protocol
            }
        },
    };
    // El usuario para las líneas que no lo traigan en el host: el de su
    // columna y, si no la hay, el de la ventana (o el de la carpeta).
    let column_user = value(Column::User);
    let fallback_user = match column_user.is_empty() {
        true => user,
        false => column_user.as_str(),
    };
    // El mismo analizador que la conexión rápida: `usuario@host[:puerto]`,
    // un host a secas o una orden `ssh` entera (que solo se lee).
    let mut quick = match util::parse_quick_connect(&target, protocol) {
        Ok(quick) => quick,
        // Sin usuario, SSH no vale: se prueba con el que haya.
        Err(first) if protocol.is_ssh() && !fallback_user.is_empty() => {
            match util::parse_quick_connect(&util::with_user(&target, fallback_user), protocol) {
                Ok(quick) => quick,
                Err(_) => {
                    row.error = Some(first);
                    return row;
                }
            }
        }
        Err(e) => {
            row.error = Some(e);
            return row;
        }
    };
    quick.resolve_jump(tree);
    row.warnings.extend(quick.warnings);
    let mut session = quick.session;
    if !looks_like_host(&session.host) {
        row.error = Some(trf!(
            "«{equipo}» no parece un equipo: no se crea",
            equipo = session.host.chars().take(60).collect::<String>()
        ));
        return row;
    }

    // Lo común de la ventana; lo que trae la línea manda sobre ello.
    let line_key = (session.auth == AuthMethod::Key).then(|| session.key_path.clone());
    session.tags = common.tags.clone();
    session.color = common.color;
    session.auth = common.auth;
    session.key_path = common.key_path.trim().to_string();
    match (line_key, value(Column::Key)) {
        (Some(key), _) => {
            session.auth = AuthMethod::Key;
            session.key_path = key;
        }
        (None, key) if !key.is_empty() => {
            session.auth = AuthMethod::Key;
            session.key_path = key;
        }
        (None, _) => {}
    }
    if session.auth != AuthMethod::Key {
        session.key_path.clear();
    }
    if session.username.is_empty() && !fallback_user.is_empty() {
        session.username = fallback_user.to_string();
    }
    // El usuario que trae el host manda sobre el de la columna (como en
    // OpenSSH, y se dice); el de la ventana, no.
    if !column_user.is_empty() && session.username != column_user {
        let from_target = target.contains('@') && !session.username.is_empty();
        if from_target {
            row.warnings.push(trf!(
                "El usuario del host («{destino}») manda sobre el de la columna («{columna}»)",
                destino = session.username.clone(),
                columna = column_user
            ));
        } else {
            session.username = column_user;
        }
    }
    let column_port = value(Column::Port);
    if !column_port.is_empty() {
        match column_port.parse::<u16>() {
            Ok(port) if port > 0 => {
                if session.port != protocol.default_port() && session.port != port {
                    row.warnings.push(trf!(
                        "La línea trae dos puertos: se usa el de la columna ({puerto})",
                        puerto = port
                    ));
                }
                session.port = port;
            }
            _ => row.warnings.push(trf!(
                "«{puerto}» no es un puerto válido: se usa el de siempre",
                puerto = column_port
            )),
        }
    }
    if !single {
        session.name = value(Column::Name);
        session.notes = value(Column::Notes);
        let tags = value(Column::Tags);
        if !tags.is_empty() {
            let mut all = session.tags.clone();
            all.extend(crate::tags::parse(&tags));
            crate::tags::sanitize(&mut all);
            session.tags = all;
        }
    }
    session.name = clean_text(&session.name, 80);
    session.notes = clean_text(&session.notes, 500);
    // La ruta de la clave también viene de la lista pegada.
    session.key_path = clean_text(&session.key_path, 500);
    crate::tags::sanitize(&mut session.tags);
    if !looks_like_user(&session.username) {
        row.error = Some(trf!(
            "«{usuario}» no parece un usuario: no se crea",
            usuario = session.username.chars().take(60).collect::<String>()
        ));
        return row;
    }

    // Se comprueba tal como se creará: con lo que herede de su carpeta.
    let resolved = tree.resolve(&session, common.parent);
    if let Err(e) = resolved.validate() {
        row.error = Some(e);
        return row;
    }
    row.session = Some(session);
    row
}

/// Un texto de la lista listo para guardarse: sin caracteres de control y
/// acotado.
fn clean_text(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

// ----------------------------------------------------------------------
// La ventana
// ----------------------------------------------------------------------

/// Lo que la ventana pide hacer.
pub(super) enum BulkResult {
    Open,
    Cancelled,
    /// Crear estos equipos en esa carpeta.
    Create {
        parent: Option<Uuid>,
        sessions: Vec<Session>,
    },
}

/// La ventana de «Crear varios equipos de una lista».
pub(super) struct BulkHosts {
    /// Lo pegado, tal cual.
    text: String,
    common: Common,
    /// Lo entendido de lo pegado con esas opciones.
    parsed: Parsed,
    /// Las opciones con las que se leyó (para volver a leerlo al cambiarlas).
    read_with: Common,
    /// Etiquetas comunes, con las sugerencias de las que ya se usan.
    tags: super::tags_view::TagsField,
}

impl BulkHosts {
    pub(super) fn new(parent: Option<Uuid>) -> Self {
        let common = Common {
            parent,
            ..Default::default()
        };
        Self {
            text: String::new(),
            common: common.clone(),
            parsed: Parsed::default(),
            read_with: common,
            tags: Default::default(),
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, tree: &Tree) -> BulkResult {
        let mut result = BulkResult::Open;
        let mut open = true;
        let mut reread = false;
        let max_height = (ctx.content_rect().height() - 490.0).max(120.0);
        egui::Window::new(tr("Crear varios equipos de una lista"))
            .id(egui::Id::unique("hosts_bulk"))
            .frame(super::chrome::window_frame(ctx))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(620.0);
                ui.weak(tr(
                    "Un equipo por línea: usuario@host:puerto, un host a secas, una orden ssh \
                     entera o un CSV con cabecera. Las líneas vacías y las que empiezan por # se \
                     saltan.",
                ));
                // (En su propia zona con desplazamiento: una lista larga no
                // puede estirar la ventana más que la pantalla.)
                let text = &mut self.text;
                let paste = egui::ScrollArea::vertical()
                    .id_salt("hosts_bulk_paste")
                    .max_height(PASTE_HEIGHT)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(text)
                                .id_salt("hosts_bulk_text")
                                .font(egui::TextStyle::Monospace)
                                .desired_rows(6)
                                .desired_width(f32::INFINITY)
                                .hint_text(tr("ana@web-01, ana@web-02:2222, un host por línea…")),
                        )
                    });
                reread |= paste.inner.changed();
                ui.add_space(4.0);
                self.common_ui(ui, tree);
                ui.separator();
                self.preview_ui(ui, max_height);
                ui.separator();
                ui.horizontal(|ui| {
                    let count = self.parsed.chosen();
                    let label = trf!("➕ Crear {n} equipo(s)", n = count);
                    if ui
                        .add_enabled(count > 0, egui::Button::new(label))
                        .on_disabled_hover_text(tr("Pega una lista y marca lo que quieras crear"))
                        .clicked()
                    {
                        result = BulkResult::Create {
                            parent: self.common.parent,
                            sessions: self.parsed.chosen_sessions(),
                        };
                    }
                    if ui.button(tr("Cancelar")).clicked() {
                        result = BulkResult::Cancelled;
                    }
                    if self.parsed.failed() > 0 {
                        ui.colored_label(
                            crate::theme::warn_color(),
                            trf!("{n} línea(s) sin entender", n = self.parsed.failed()),
                        );
                    }
                });
            });
        if !open {
            result = BulkResult::Cancelled;
        }
        if reread || self.common != self.read_with {
            self.parsed = parse(&self.text, &self.common, tree);
            self.read_with = self.common.clone();
        }
        result
    }

    /// Lo común a todos: carpeta, protocolo, usuario, autenticación,
    /// etiquetas y color.
    fn common_ui(&mut self, ui: &mut egui::Ui, tree: &Tree) {
        let Self {
            common: c,
            tags: tags_field,
            ..
        } = self;
        egui::Grid::new("hosts_bulk_common")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr("Carpeta"));
                let folders = tree.folder_paths();
                let current = c
                    .parent
                    .and_then(|id| folders.iter().find(|(fid, _)| *fid == id))
                    .map(|(_, path)| path.clone())
                    .unwrap_or_else(|| tr("(raíz)").into());
                egui::ComboBox::from_id_salt("hosts_bulk_folder")
                    .selected_text(mask::names(&current))
                    .width(FIELD_WIDTH)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut c.parent, None, tr("(raíz)"));
                        for (id, path) in &folders {
                            ui.selectable_value(&mut c.parent, Some(*id), mask::names(path));
                        }
                    });
                ui.end_row();

                ui.label(tr("Protocolo"));
                ui.horizontal(|ui| {
                    for p in Protocol::ALL {
                        ui.selectable_value(&mut c.protocol, p, tr(p.label()));
                    }
                });
                ui.end_row();

                ui.label(tr("Usuario"));
                let hint = match tree.inherited(c.parent).username {
                    Some((folder, user)) => trf!(
                        "{user} (de la carpeta «{folder}»)",
                        user = mask::user(&user),
                        folder = mask::folder(&folder)
                    ),
                    None => tr("para las líneas que no lo traigan").to_string(),
                };
                ui.add(
                    egui::TextEdit::singleline(&mut c.username)
                        .hint_text(hint)
                        .desired_width(FIELD_WIDTH),
                );
                ui.end_row();

                if c.protocol.is_ssh() {
                    ui.label(tr("Autenticación"));
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            for m in AuthMethod::ALL {
                                ui.selectable_value(&mut c.auth, m, tr(m.label()));
                            }
                        });
                        if c.auth == AuthMethod::Key {
                            ui.add(
                                egui::TextEdit::singleline(&mut c.key_path)
                                    .hint_text("~/.ssh/id_ed25519")
                                    .desired_width(FIELD_WIDTH),
                            );
                        }
                    });
                    ui.end_row();
                }

                ui.label(tr("Etiquetas"));
                tags_field.ui(ui, &mut c.tags, tree, c.parent, "hosts_bulk", FIELD_WIDTH);
                ui.end_row();

                ui.label(tr("Repetidos"));
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut c.skip_repeats, true, tr("Saltarlos"));
                    ui.selectable_value(&mut c.skip_repeats, false, tr("Crearlos igual"));
                });
                ui.end_row();

                ui.label("");
                super::util::tab_color_ui(ui, tr("Color para sus pestañas"), &mut c.color);
                ui.end_row();
            });
    }

    /// La vista previa: qué se creará con cada línea y qué no se ha
    /// entendido.
    fn preview_ui(&mut self, ui: &mut egui::Ui, max_height: f32) {
        ui.horizontal(|ui| {
            ui.strong(tr("Vista previa"));
            if self.parsed.rows.is_empty() {
                ui.weak(tr("(pega la lista arriba)"));
                return;
            }
            ui.weak(trf!(
                "{n} línea(s); nada se crea hasta pulsar el botón",
                n = self.parsed.rows.len()
            ));
            if self.parsed.repeated() > 0 {
                ui.weak(trf!("{n} repetido(s)", n = self.parsed.repeated()));
            }
        });
        for note in &self.parsed.notes {
            ui.colored_label(crate::theme::warn_color(), mask::message(note));
        }
        if self.parsed.rows.is_empty() {
            return;
        }
        // (Aún no están en el árbol, pero sus nombres salen en los avisos.)
        for session in self.parsed.rows.iter().filter_map(|r| r.session.as_ref()) {
            mask::learn_session(session);
        }
        egui::ScrollArea::vertical()
            .id_salt("hosts_bulk_preview")
            .max_height(max_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut remove = None;
                for row in &mut self.parsed.rows {
                    let can = row.session.is_some();
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(can, |ui| {
                            // (El número de línea, para encontrarla.)
                            ui.checkbox(&mut row.create, row.line.to_string())
                                .on_hover_text(mask::foreign(&row.text));
                        });
                        if ui
                            .small_button("🗑")
                            .on_hover_text(tr("Quitar esta línea de la lista"))
                            .clicked()
                        {
                            remove = Some(row.line);
                        }
                        ui.add(egui::Label::new(row.summary()).truncate())
                            .on_hover_text(mask::foreign(&row.text));
                    });
                    let says =
                        row.error.is_some() || row.repeat.is_some() || !row.warnings.is_empty();
                    if says {
                        ui.indent(("hosts_bulk_row", row.line), |ui| {
                            if let Some(error) = &row.error {
                                ui.colored_label(ui.visuals().error_fg_color, mask::foreign(error));
                            }
                            if let Some(repeat) = &row.repeat {
                                ui.colored_label(crate::theme::warn_color(), mask::names(repeat));
                            }
                            for warning in &row.warnings {
                                ui.weak(format!("⚠ {}", mask::foreign(warning)));
                            }
                        });
                    }
                }
                if let Some(line) = remove {
                    self.parsed.rows.retain(|r| r.line != line);
                }
            });
    }
}

// ----------------------------------------------------------------------
// Las entradas del menú del árbol
// ----------------------------------------------------------------------

/// «➕ Crear varios de una lista…»: en el menú del hueco libre del árbol
/// (en la raíz) y en el de una carpeta.
pub(super) fn menu_entry(
    ui: &mut egui::Ui,
    parent: Option<Uuid>,
    actions: &mut Vec<super::TreeAction>,
) {
    if ui
        .button(tr("➕ Crear varios de una lista…"))
        .on_hover_text(tr(
            "Pega una lista de equipos (uno por línea o un CSV) y se crean todos de golpe, con \
             una vista previa antes",
        ))
        .clicked()
    {
        actions.push(super::TreeAction::NewFromList(parent));
        ui.close();
    }
}

/// «📋 Copiar como orden ssh»: en el clic derecho de un equipo.
pub(super) fn copy_entry(
    ui: &mut egui::Ui,
    session: &Session,
    actions: &mut Vec<super::TreeAction>,
) {
    if ui
        .button(tr("📋 Copiar como orden ssh"))
        .on_hover_text(tr(
            "Deja en el portapapeles la orden que lleva a este equipo. Nunca la contraseña ni \
             nada del baúl",
        ))
        .clicked()
    {
        actions.push(super::TreeAction::CopyAsSsh(session.id));
        ui.close();
    }
}

impl super::App {
    /// Deja en el portapapeles la orden `ssh` de un equipo del árbol, tal
    /// como se conectaría (con lo que herede de su carpeta).
    pub(super) fn copy_as_ssh(&mut self, ctx: &egui::Context, id: Uuid) {
        let Some(session) = self.tree.resolved_session(id) else {
            return;
        };
        match util::ssh_command(&session, &self.tree) {
            Ok(command) => {
                ctx.copy_text(command.text.clone());
                self.notify(
                    trf!("Copiado al portapapeles: {orden}", orden = command.text),
                    false,
                );
                if !command.notes.is_empty() {
                    self.notify(command.notes.join(" "), false);
                }
            }
            Err(e) => self.notify(e, true),
        }
    }

    /// La ventana de «Crear varios de una lista…», si está abierta.
    pub(super) fn hosts_bulk_ui(&mut self, ctx: &egui::Context) {
        let Some(window) = &mut self.hosts_bulk else {
            return;
        };
        match window.show(ctx, &self.tree) {
            BulkResult::Open => {}
            BulkResult::Cancelled => self.hosts_bulk = None,
            BulkResult::Create { parent, sessions } => {
                self.hosts_bulk = None;
                let count = sessions.len();
                let first = sessions.first().map(|s| s.id);
                for session in sessions {
                    self.tree.upsert_session(parent, session);
                }
                if let Some(id) = first {
                    self.selected = Some(id);
                }
                self.save_tree();
                self.notify(trf!("{n} equipo(s) creados", n = count), false);
            }
        }
    }
}

#[cfg(test)]
mod tests;
