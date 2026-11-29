//! Comprobaciones programadas del panel de estado: órdenes propias que se
//! ejecutan cada cierto tiempo en los equipos de una carpeta y dicen si algo
//! está bien o mal («¿está levantado nginx?», «¿quedan menos de 100 ficheros
//! en la cola?»).
//!
//! Aquí está qué es una comprobación, cómo se guarda, cómo se ejecuta una
//! vez por una conexión SSH ya abierta y cómo se juzga lo que contesta.
//! Cuándo toca cada una, los avisos y el historial son cosa de
//! [`crate::dashboard`].
//!
//! Son órdenes que se ejecutan solas en servidores: solo existen las que el
//! usuario define en la ventana del panel. Se guardan con los ajustes del
//! panel (`panel_estado` de `settings.json`) y no viajan en las carpetas
//! compartidas con compañeros. Lo que contesta el servidor es texto ajeno:
//! se acota y se enseña tal cual, sin interpretarlo.

use std::collections::BTreeSet;
use std::time::Duration;

use anyhow::Context;
use russh::{ChannelMsg, Sig};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

use crate::i18n::tr;
use crate::ssh::SshHandle;
use crate::{mark, trf};

/// Segundos entre ejecuciones: lo mínimo, lo de fábrica y lo máximo.
pub const MIN_EVERY: u32 = 30;
pub const DEFAULT_EVERY: u32 = 300;
pub const MAX_EVERY: u32 = 24 * 3600;
/// Segundos que puede tardar una ejecución.
pub const DEFAULT_TIMEOUT: u32 = 20;
pub const MAX_TIMEOUT: u32 = 300;
/// Fallos seguidos antes de avisar.
pub const DEFAULT_FAILURES: u32 = 2;
pub const MAX_FAILURES: u32 = 20;
/// Comprobaciones que se guardan, como mucho.
pub const MAX_CHECKS: usize = 50;
pub const MAX_NAME: usize = 40;
pub const MAX_COMMAND: usize = 2000;
pub const MAX_TEXT: usize = 200;
/// Bytes de salida que se leen de cada ejecución para juzgarla; el resto
/// se descarta según llega.
pub const MAX_OUTPUT: usize = 64 * 1024;
/// Caracteres de la salida que se guardan para enseñarlos.
pub const MAX_SHOWN: usize = 2000;

// ----------------------------------------------------------------------
// Definición
// ----------------------------------------------------------------------

/// Cuándo se da por buena una comprobación.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pass {
    /// La orden termina con código 0.
    #[default]
    ExitZero,
    /// La salida contiene un texto.
    Contains,
    /// La salida no contiene un texto.
    NotContains,
    /// El primer número de la salida es menor que un valor.
    Below,
    /// El primer número de la salida es mayor que un valor.
    Above,
}

impl Pass {
    pub const ALL: [Pass; 5] = [
        Pass::ExitZero,
        Pass::Contains,
        Pass::NotContains,
        Pass::Below,
        Pass::Above,
    ];

    /// Nombre con el que se guarda.
    fn key(self) -> &'static str {
        match self {
            Pass::ExitZero => "codigo_cero",
            Pass::Contains => "contiene",
            Pass::NotContains => "no_contiene",
            Pass::Below => "menor_que",
            Pass::Above => "mayor_que",
        }
    }

    /// Cómo se le nombra al usuario (se traduce al pintar).
    pub fn label(self) -> &'static str {
        match self {
            Pass::ExitZero => mark!("el código de salida es 0"),
            Pass::Contains => mark!("la salida contiene el texto"),
            Pass::NotContains => mark!("la salida no contiene el texto"),
            Pass::Below => mark!("el primer número de la salida es menor que"),
            Pass::Above => mark!("el primer número de la salida es mayor que"),
        }
    }

    pub fn needs_text(self) -> bool {
        matches!(self, Pass::Contains | Pass::NotContains)
    }

    pub fn needs_value(self) -> bool {
        matches!(self, Pass::Below | Pass::Above)
    }
}

impl Serialize for Pass {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for Pass {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let key = String::deserialize(d)?;
        // Una condición que esta versión no conozca no se cambia por otra
        // (daría por bueno lo que no lo es): la comprobación entera se
        // descarta al leer la lista (véase [`lenient`]).
        Self::ALL
            .into_iter()
            .find(|pass| pass.key() == key)
            .ok_or_else(|| serde::de::Error::custom("condición desconocida"))
    }
}

/// Una comprobación, como la define el usuario y como se guarda.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Check {
    #[serde(rename = "id")]
    pub id: Uuid,
    /// Carpeta en cuyos equipos (y en los de sus subcarpetas) se ejecuta;
    /// `None` son todos.
    #[serde(rename = "carpeta")]
    pub folder: Option<Uuid>,
    #[serde(rename = "nombre")]
    pub name: String,
    #[serde(rename = "orden")]
    pub command: String,
    /// Segundos entre ejecuciones.
    #[serde(rename = "cada")]
    pub every: u32,
    /// Segundos que puede tardar antes de darla por fallida.
    #[serde(rename = "tiempo_maximo")]
    pub timeout: u32,
    #[serde(rename = "buena_si")]
    pub pass: Pass,
    /// Texto que la salida debe contener (o no).
    #[serde(rename = "texto")]
    pub text: String,
    /// Valor con el que se compara el primer número de la salida.
    #[serde(rename = "valor")]
    pub value: f64,
    /// Fallos seguidos antes de avisar.
    #[serde(rename = "fallos")]
    pub failures: u32,
    #[serde(rename = "activa")]
    pub enabled: bool,
}

impl Default for Check {
    fn default() -> Self {
        Self {
            id: Uuid::nil(),
            folder: None,
            name: String::new(),
            command: String::new(),
            every: DEFAULT_EVERY,
            timeout: DEFAULT_TIMEOUT,
            pass: Pass::ExitZero,
            text: String::new(),
            value: 0.0,
            failures: DEFAULT_FAILURES,
            enabled: true,
        }
    }
}

/// Deja un texto en una sola línea, sin caracteres de control y con un
/// largo máximo.
fn single_line(text: &str, max: usize) -> String {
    text.trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

impl Check {
    /// Una nueva, vacía, para los equipos de una carpeta.
    pub fn new(folder: Option<Uuid>) -> Self {
        Self {
            id: Uuid::new_v4(),
            folder,
            ..Default::default()
        }
    }

    /// Deja cada valor dentro de sus límites.
    pub fn sanitize(&mut self) {
        if self.id.is_nil() {
            self.id = Uuid::new_v4();
        }
        self.name = single_line(&self.name, MAX_NAME);
        // La orden puede tener varias líneas; lo que no puede es traer
        // caracteres que un terminal no enseñaría.
        self.command = self
            .command
            .trim()
            .chars()
            .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
            .take(MAX_COMMAND)
            .collect();
        if self.name.is_empty() {
            self.name = single_line(&self.command, 24);
        }
        self.every = self.every.clamp(MIN_EVERY, MAX_EVERY);
        self.timeout = self.timeout.clamp(1, MAX_TIMEOUT.min(self.every));
        self.failures = self.failures.clamp(1, MAX_FAILURES);
        self.text = self.text.chars().take(MAX_TEXT).collect();
        if !self.value.is_finite() {
            self.value = 0.0;
        }
    }

    /// Se puede guardar: tiene orden y, si la condición lo pide, texto.
    pub fn problem(&self) -> Option<&'static str> {
        if self.command.trim().is_empty() {
            Some(mark!("Falta la orden"))
        } else if self.pass.needs_text() && self.text.is_empty() {
            Some(mark!("Falta el texto que se busca en la salida"))
        } else {
            None
        }
    }

    /// Cuándo se da por buena, con su texto o su valor.
    pub fn condition(&self) -> Condition {
        match self.pass {
            Pass::ExitZero => Condition::ExitZero,
            Pass::Contains => Condition::Contains(self.text.clone()),
            Pass::NotContains => Condition::NotContains(self.text.clone()),
            Pass::Below => Condition::Below(self.value),
            Pass::Above => Condition::Above(self.value),
        }
    }

    /// Lo que el panel necesita para ejecutarla.
    pub fn spec(&self) -> CheckSpec {
        let mut clean = self.clone();
        clean.sanitize();
        let every = Duration::from_secs(u64::from(clean.every));
        CheckSpec {
            id: clean.id,
            condition: clean.condition(),
            name: clean.name,
            command: clean.command,
            every,
            // Tras un fallo se repite antes, para confirmarlo sin esperar
            // el intervalo entero.
            retry: (every / 5).clamp(Duration::from_secs(10), Duration::from_secs(60)),
            timeout: Duration::from_secs(u64::from(clean.timeout)),
            failures: clean.failures,
        }
    }

    /// «el código de salida es 0», «la salida contiene el texto «active»»…
    pub fn condition_label(&self) -> String {
        self.condition().label()
    }
}

/// «5 min», «45 s».
pub fn every_label(secs: u64) -> String {
    if secs >= 60 && secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else {
        format!("{secs} s")
    }
}

/// Sanea la lista: cada comprobación dentro de sus límites, sin las que no
/// tienen orden, sin identificadores repetidos y sin pasar del tope.
pub fn sanitize(checks: &mut Vec<Check>) {
    let mut seen = BTreeSet::new();
    checks.retain_mut(|check| {
        check.sanitize();
        check.problem().is_none() && seen.insert(check.id)
    });
    checks.truncate(MAX_CHECKS);
}

/// Lee la lista guardada sin que una comprobación ilegible (de otra
/// versión, o estropeada a mano) deje sin leer el resto de los ajustes: la
/// que no se entiende se descarta.
pub fn lenient<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Check>, D::Error> {
    let serde_json::Value::Array(items) = serde_json::Value::deserialize(d)? else {
        return Ok(vec![]);
    };
    Ok(items
        .into_iter()
        .filter_map(|item| serde_json::from_value(item).ok())
        .collect())
}

/// Ejemplos que se pueden añadir con un clic (y retocar antes de guardar).
pub fn examples(folder: Option<Uuid>) -> Vec<(&'static str, Check)> {
    let example = |name: &str, command: &str, pass, value| Check {
        name: name.to_string(),
        command: command.to_string(),
        pass,
        value,
        ..Check::new(folder)
    };
    vec![
        (
            mark!("Servicio de systemd activo"),
            example(
                tr("nginx activo"),
                "systemctl is-active nginx",
                Pass::ExitZero,
                0.0,
            ),
        ),
        (
            mark!("Puerto local a la escucha"),
            example(
                tr("puerto 5432"),
                "ss -ltn | grep -E ':5432[[:space:]]'",
                Pass::ExitZero,
                0.0,
            ),
        ),
        (
            mark!("Espacio ocupado en un directorio"),
            example(
                tr("espacio en /var"),
                "df -P /var | awk 'NR==2 {print $5}'",
                Pass::Below,
                90.0,
            ),
        ),
    ]
}

// ----------------------------------------------------------------------
// Juicio
// ----------------------------------------------------------------------

/// Cuándo se da por buena una ejecución.
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    ExitZero,
    Contains(String),
    NotContains(String),
    Below(f64),
    Above(f64),
}

/// Un número como se le enseña al usuario: sin decimales si no los tiene.
pub fn number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        crate::i18n::decimal(value, 2)
    }
}

/// El primer número suelto de un texto: con signo y con decimales (punto o
/// coma). Las cifras pegadas a una palabra («eth0», «sda1», «x86_64») no
/// cuentan.
pub fn first_number(text: &str) -> Option<f64> {
    let chars: Vec<char> = text.chars().collect();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        if i > 0 && word(chars[i - 1]) {
            // Parte de una palabra: se salta entera.
            while i < chars.len() && word(chars[i]) {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        if i + 1 < chars.len() && matches!(chars[i], '.' | ',') && chars[i + 1].is_ascii_digit() {
            i += 1;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
        }
        let digits: String = chars[start..i]
            .iter()
            .map(|c| if *c == ',' { '.' } else { *c })
            .collect();
        // Un «-» justo delante es su signo, salvo que una dos palabras.
        let negative =
            start > 0 && chars[start - 1] == '-' && (start < 2 || !word(chars[start - 2]));
        let value: f64 = digits.parse().ok()?;
        return Some(if negative { -value } else { value }).filter(|v| v.is_finite());
    }
    None
}

impl Condition {
    /// «el código de salida es 0», «la salida contiene el texto «active»»…
    pub fn label(&self) -> String {
        let (pass, detail) = match self {
            Condition::ExitZero => (Pass::ExitZero, None),
            Condition::Contains(text) => (Pass::Contains, Some(format!("«{text}»"))),
            Condition::NotContains(text) => (Pass::NotContains, Some(format!("«{text}»"))),
            Condition::Below(value) => (Pass::Below, Some(number(*value))),
            Condition::Above(value) => (Pass::Above, Some(number(*value))),
        };
        match detail {
            Some(detail) => format!("{} {detail}", tr(pass.label())),
            None => tr(pass.label()).to_string(),
        }
    }

    /// Juzga una ejecución que ha terminado: si se da por buena y por qué.
    /// `code` es su código de salida (`None` si murió por una señal o el
    /// servidor no lo dio).
    pub fn judge(&self, code: Option<u32>, output: &str) -> (bool, String) {
        let exit = || match code {
            Some(code) => trf!("código {code}", code),
            None => tr("terminó sin código de salida").to_string(),
        };
        let quoted = |text: &str| crate::dashboard::brief(text, 60);
        match self {
            Condition::ExitZero => (code == Some(0), exit()),
            Condition::Contains(text) => {
                if output.contains(text.as_str()) {
                    (
                        true,
                        trf!("la salida contiene «{texto}»", texto = quoted(text)),
                    )
                } else {
                    (
                        false,
                        trf!("la salida no contiene «{texto}»", texto = quoted(text)),
                    )
                }
            }
            Condition::NotContains(text) => {
                // Que el texto no aparezca porque la orden ni siquiera
                // llegó a ejecutarse no es una buena noticia.
                match code {
                    Some(code @ (126 | 127)) => (
                        false,
                        trf!("la orden no se pudo ejecutar (código {code})", code),
                    ),
                    None => (false, exit()),
                    Some(_) if output.contains(text.as_str()) => (
                        false,
                        trf!("la salida contiene «{texto}»", texto = quoted(text)),
                    ),
                    Some(_) => (
                        true,
                        trf!("la salida no contiene «{texto}»", texto = quoted(text)),
                    ),
                }
            }
            Condition::Below(limit) | Condition::Above(limit) => {
                let Some(value) = first_number(output) else {
                    return (false, tr("la salida no trae ningún número").to_string());
                };
                let (n, limite) = (number(value), number(*limit));
                match (self, value < *limit, value > *limit) {
                    (Condition::Below(_), true, _) => {
                        (true, trf!("{n} es menor que {limite}", n, limite))
                    }
                    (Condition::Below(_), false, _) => {
                        (false, trf!("{n} no es menor que {limite}", n, limite))
                    }
                    (_, _, true) => (true, trf!("{n} es mayor que {limite}", n, limite)),
                    (_, _, false) => (false, trf!("{n} no es mayor que {limite}", n, limite)),
                }
            }
        }
    }
}

// ----------------------------------------------------------------------
// Ejecución
// ----------------------------------------------------------------------

/// Una comprobación lista para ejecutarse: lo que el panel necesita saber
/// de ella. Sale de [`Check::spec`], ya saneada.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckSpec {
    pub id: Uuid,
    pub name: String,
    pub command: String,
    /// Cada cuánto se ejecuta.
    pub every: Duration,
    /// Cuánto se espera para repetirla tras un fallo aún sin confirmar.
    pub retry: Duration,
    /// Lo que puede tardar.
    pub timeout: Duration,
    pub condition: Condition,
    /// Fallos seguidos antes de avisar.
    pub failures: u32,
}

impl CheckSpec {
    /// Es la misma prueba (misma orden, misma condición): lo que se sabía
    /// de ella sigue valiendo aunque cambien su nombre o su intervalo.
    pub fn same_test(&self, other: &CheckSpec) -> bool {
        self.id == other.id && self.command == other.command && self.condition == other.condition
    }
}

/// En qué queda una ejecución.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    /// No se pudo ejecutar: no dice nada de cómo está el equipo.
    Unknown,
}

/// Resultado de una ejecución.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub verdict: Verdict,
    /// Por qué, en una frase.
    pub detail: String,
    /// Lo que escribió la orden, acotado y sin caracteres de control.
    pub output: String,
}

impl Report {
    fn unknown(detail: String) -> Self {
        Self {
            verdict: Verdict::Unknown,
            detail,
            output: String::new(),
        }
    }
}

/// La salida de una orden como se guarda para enseñarla: es texto que
/// escribe el servidor, así que se le quitan los caracteres de control (un
/// terminal los interpretaría; aquí solo se ven) y se recorta.
pub fn shown_output(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0;
    for c in text.chars() {
        if count == MAX_SHOWN {
            out.push('…');
            break;
        }
        match c {
            '\r' => continue,
            '\n' | '\t' => out.push(c),
            c if c.is_control() => out.push('·'),
            c => out.push(c),
        }
        count += 1;
    }
    out.trim_end().to_string()
}

/// Cómo se lanza la orden de una comprobación en el servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    /// Tal cual, como `ssh equipo 'orden'`: vale para cualquier servidor
    /// que deje ejecutar órdenes (un router, un Windows), pero si la orden
    /// se atasca solo se puede pedir al servidor que la pare.
    Plain,
    /// Con vigilante: para los servidores con shell POSIX. La orden la
    /// sigue interpretando la shell del usuario, pero si se cierra el canal
    /// (se agotó el tiempo, se cayó la conexión, se cerró el panel) muere
    /// con todo lo que haya lanzado, en vez de quedarse en el servidor; y
    /// lo que deje en marcha al terminar, también.
    Guarded,
}

/// El vigilante: un guion de `sh` que lee la orden por la entrada (primero
/// cuántos bytes ocupa), la ejecuta con la shell del usuario y, aparte,
/// espera a que la entrada se cierre para matar a todo el grupo de procesos
/// de la sesión. La entrada se cierra al agotarse el tiempo (se manda el
/// fin), al cerrarse el canal o la conexión y, con OpenSSH, también en
/// cuanto la orden termina: lo que haya dejado en marcha no se queda en el
/// servidor. No lleva comillas simples, barras invertidas ni `!`, para que
/// lo entienda cualquier shell de entrada, que solo tiene que lanzar `sh`.
const GUARD: &str = concat!(
    "exec sh -c '",
    "IFS= read -r n; ",
    r#"c=$(dd bs=1 count="$n" 2>/dev/null); "#,
    r#"if [ -z "$c" ]; then exit 125; fi; "#,
    "exec 3<&0; ",
    r#"(cat <&3; trap "" TERM; kill -TERM 0; sleep 2; kill -KILL 0) >/dev/null 2>&1 & "#,
    r#""${SHELL:-sh}" -c "$c" </dev/null 3<&-"#,
    "'"
);

/// Lo que se espera el cierre del canal una vez que la orden ha dado su
/// código de salida: lo que tarde en llegar la salida que quedara. Si algo
/// que la orden dejó en marcha mantiene el canal abierto, no se espera más.
const DRAIN: Duration = Duration::from_millis(1500);

/// Ejecuta una vez la comprobación por una conexión ya abierta (en un canal
/// propio, sin terminal) y juzga lo que contesta. No tarda más que su
/// tiempo máximo: si lo agota, pide al servidor que pare la orden y cierra
/// el canal.
pub async fn run(handle: &SshHandle, spec: &CheckSpec, launch: Launch) -> Report {
    let mut deadline = tokio::time::Instant::now() + spec.timeout;
    let open = async {
        let channel = handle
            .channel_open_session()
            .await
            .context(tr("El servidor no dejó abrir otro canal"))?;
        match launch {
            Launch::Plain => channel.exec(true, spec.command.as_bytes()).await,
            Launch::Guarded => {
                channel.exec(true, GUARD).await?;
                let mut input = format!("{}\n", spec.command.len()).into_bytes();
                input.extend_from_slice(spec.command.as_bytes());
                channel.data(&input[..]).await
            }
        }
        .context(tr("No se pudo lanzar la orden"))?;
        anyhow::Ok(channel)
    };
    let mut channel = match tokio::time::timeout_at(deadline, open).await {
        Ok(Ok(channel)) => channel,
        Ok(Err(e)) => return Report::unknown(format!("{e:#}")),
        Err(_) => return Report::unknown(tr("el servidor no contestó a tiempo").to_string()),
    };
    let mut output: Vec<u8> = vec![];
    let mut code = None;
    let mut accepted = false;
    let mut signalled = false;
    loop {
        let message = tokio::select! {
            message = channel.wait() => message,
            _ = tokio::time::sleep_until(deadline) => {
                // Cerrar la entrada despierta al vigilante, que mata la
                // orden y lo que haya lanzado. Sin vigilante, cerrar el
                // canal no para nada: se manda además una señal (los
                // servidores que la admiten matan con ella a todo el grupo).
                let stop = async {
                    let _ = channel.eof().await;
                    let _ = channel.signal(Sig::TERM).await;
                    let _ = channel.close().await;
                };
                let _ = tokio::time::timeout(Duration::from_secs(3), stop).await;
                if code.is_some() {
                    // Terminó; era el canal lo que no se cerraba.
                    break;
                }
                return Report {
                    verdict: Verdict::Fail,
                    detail: trf!("no terminó en {secs} s", secs = spec.timeout.as_secs().max(1)),
                    output: shown_output(&String::from_utf8_lossy(&output)),
                };
            }
        };
        match message {
            Some(ChannelMsg::Success) => accepted = true,
            Some(ChannelMsg::Failure) if !accepted => {
                return Report::unknown(tr("el servidor no aceptó ejecutar la orden").to_string());
            }
            Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                let room = MAX_OUTPUT.saturating_sub(output.len());
                output.extend_from_slice(&data[..data.len().min(room)]);
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => {
                code = Some(exit_status);
                deadline = deadline.min(tokio::time::Instant::now() + DRAIN);
            }
            Some(ChannelMsg::ExitSignal { .. }) => signalled = true,
            Some(ChannelMsg::Close) => break,
            // El canal se acaba sin que el servidor lo cierre: se cayó la
            // conexión. Si la orden no había terminado, no se sabe cómo
            // habría acabado (darla por fallida sería avisar en falso).
            None if code.is_none() && !signalled => {
                return Report::unknown(tr("se perdió la conexión con el servidor").to_string());
            }
            None => break,
            Some(_) => {}
        }
    }
    // (Por si el servidor no lo ha dado ya por cerrado.)
    let _ = channel.close().await;
    let text = String::from_utf8_lossy(&output);
    let (passed, detail) = spec.condition.judge(code, &text);
    Report {
        verdict: if passed { Verdict::Pass } else { Verdict::Fail },
        detail,
        output: shown_output(&text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_judge_code_text_and_numbers() {
        let judge = |condition: &Condition, code, output: &str| condition.judge(code, output);
        // Código de salida.
        assert_eq!(
            judge(&Condition::ExitZero, Some(0), "lo que sea"),
            (true, "código 0".into())
        );
        assert_eq!(
            judge(&Condition::ExitZero, Some(3), "inactive\n"),
            (false, "código 3".into())
        );
        assert_eq!(
            judge(&Condition::ExitZero, None, ""),
            (false, "terminó sin código de salida".into())
        );
        // Texto: solo mira la salida, con sus mayúsculas.
        let has = Condition::Contains("active (running)".into());
        assert_eq!(
            judge(
                &has,
                Some(0),
                "● nginx\n   Active: active (running) since…\n"
            ),
            (true, "la salida contiene «active (running)»".into())
        );
        assert_eq!(
            judge(&has, Some(0), "Active (Running)"),
            (false, "la salida no contiene «active (running)»".into())
        );
        assert!(
            judge(&has, Some(1), "active (running)").0,
            "el código no cuenta"
        );
        assert!(!judge(&has, Some(0), "").0);
        let lacks = Condition::NotContains("ERROR".into());
        assert_eq!(
            judge(&lacks, Some(0), "todo bien\n"),
            (true, "la salida no contiene «ERROR»".into())
        );
        assert_eq!(
            judge(&lacks, Some(0), "línea\nERROR: disco\n"),
            (false, "la salida contiene «ERROR»".into())
        );
        assert!(judge(&lacks, Some(1), "").0);
        // Que no aparezca porque la orden no existe no es buena señal.
        assert_eq!(
            judge(&lacks, Some(127), "sh: 1: comprobar: not found\n"),
            (false, "la orden no se pudo ejecutar (código 127)".into())
        );
        assert!(!judge(&lacks, Some(126), "").0);
        assert!(!judge(&lacks, None, "").0);
        // Números.
        let below = Condition::Below(100.0);
        assert_eq!(
            judge(&below, Some(0), "42\n"),
            (true, "42 es menor que 100".into())
        );
        assert_eq!(
            judge(&below, Some(0), "100\n"),
            (false, "100 no es menor que 100".into())
        );
        assert_eq!(
            judge(&below, Some(0), "sin cifras"),
            (false, "la salida no trae ningún número".into())
        );
        assert!(judge(&below, Some(5), "7").0, "el código no cuenta");
        let above = Condition::Above(0.5);
        assert_eq!(
            judge(&above, Some(0), "load 0.75"),
            (true, "0,75 es mayor que 0,50".into())
        );
        assert_eq!(
            judge(&above, Some(0), "0.5"),
            (false, "0,50 no es mayor que 0,50".into())
        );
        assert!(!judge(&above, Some(0), "").0);
    }

    #[test]
    fn the_first_loose_number_is_read() {
        let cases: [(&str, Option<f64>); 22] = [
            ("42", Some(42.0)),
            ("  17 ficheros\n", Some(17.0)),
            ("45%", Some(45.0)),
            ("Uso: 87.5 %", Some(87.5)),
            ("0,15 de carga", Some(0.15)),
            ("-3 grados", Some(-3.0)),
            ("temp=-3.5", Some(-3.5)),
            ("x -5", Some(-5.0)),
            ("x - 5", Some(5.0)),
            ("a-5", Some(5.0)),
            ("3-5", Some(3.0)),
            // Cifras pegadas a una palabra no son un número suelto.
            ("eth0: 12 errores", Some(12.0)),
            ("/dev/sda1 93%", Some(93.0)),
            ("x86_64 8", Some(8.0)),
            ("v2 7", Some(7.0)),
            ("año2024", None),
            ("1.2.3", Some(1.2)),
            ("10:30", Some(10.0)),
            ("5.", Some(5.0)),
            ("", None),
            ("sin números", None),
            ("١٢٣", None),
        ];
        for (text, expected) in cases {
            assert_eq!(first_number(text), expected, "{text:?}");
        }
        // Un número imposible no se da por bueno ni por malo: no hay número.
        assert_eq!(first_number(&"9".repeat(400)), None);
        assert_eq!(number(100.0), "100");
        assert_eq!(number(-2.0), "-2");
        assert_eq!(number(0.126), "0,13");
    }

    #[test]
    fn checks_are_kept_within_bounds() {
        let mut check = Check {
            name: "  nginx\tarriba\n ".into(),
            command: "  systemctl is-active nginx\u{1b}[31m\0\r\n  echo fin\n".into(),
            every: 1,
            timeout: 9999,
            failures: 0,
            value: f64::NAN,
            text: "x".repeat(1000),
            ..Default::default()
        };
        check.sanitize();
        assert!(!check.id.is_nil());
        assert_eq!(check.name, "nginx arriba");
        assert_eq!(check.command, "systemctl is-active nginx[31m\n  echo fin");
        assert_eq!((check.every, check.timeout), (MIN_EVERY, MIN_EVERY));
        assert_eq!((check.failures, check.value), (1, 0.0));
        assert_eq!(check.text.chars().count(), MAX_TEXT);
        // Sin nombre, se llama como su orden.
        let mut unnamed = Check {
            command: "systemctl is-active postgresql@16-main".into(),
            every: 7 * 24 * 3600,
            timeout: 4000,
            failures: 99,
            ..Default::default()
        };
        unnamed.sanitize();
        assert_eq!(unnamed.name, "systemctl is-active post");
        assert_eq!(
            (unnamed.every, unnamed.timeout, unnamed.failures),
            (MAX_EVERY, MAX_TIMEOUT, MAX_FAILURES)
        );
        // La lista: fuera las que no tienen orden o repiten identificador,
        // y no más del tope.
        let good = |name: &str| Check {
            name: name.into(),
            command: "true".into(),
            ..Check::new(None)
        };
        let first = good("uno");
        let mut list = vec![
            first.clone(),
            Check {
                command: "  ".into(),
                ..good("vacía")
            },
            Check {
                name: "repetida".into(),
                ..first.clone()
            },
            Check {
                pass: Pass::Contains,
                ..good("sin texto")
            },
            good("dos"),
        ];
        sanitize(&mut list);
        let names: Vec<&str> = list.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["uno", "dos"]);
        let mut many: Vec<Check> = (0..200).map(|i| good(&format!("c{i}"))).collect();
        sanitize(&mut many);
        assert_eq!(many.len(), MAX_CHECKS);
        // Lo que se ejecuta sale ya saneado, con su repetición tras un fallo.
        let spec = Check {
            every: 5,
            timeout: 500,
            ..good("x")
        }
        .spec();
        assert_eq!(spec.every, Duration::from_secs(30));
        assert_eq!(spec.timeout, Duration::from_secs(30));
        assert_eq!(spec.retry, Duration::from_secs(10));
        assert_eq!(good("x").spec().retry, Duration::from_secs(60));
        assert_eq!(good("x").spec().every, Duration::from_secs(300));
        assert_eq!(good("x").spec().failures, 2);
    }

    #[test]
    fn checks_are_saved_with_readable_names_and_read_leniently() {
        #[derive(Deserialize)]
        struct Holder {
            #[serde(deserialize_with = "lenient")]
            checks: Vec<Check>,
        }
        let id = Uuid::new_v4();
        let folder = Uuid::new_v4();
        let check = Check {
            id,
            folder: Some(folder),
            name: "cola".into(),
            command: "ls /var/spool/cola | wc -l".into(),
            every: 60,
            timeout: 10,
            pass: Pass::Below,
            text: String::new(),
            value: 100.0,
            failures: 3,
            enabled: false,
        };
        let json = serde_json::to_string(&check).unwrap();
        assert_eq!(
            json,
            format!(
                r#"{{"id":"{id}","carpeta":"{folder}","nombre":"cola","orden":"ls /var/spool/cola | wc -l","cada":60,"tiempo_maximo":10,"buena_si":"menor_que","texto":"","valor":100.0,"fallos":3,"activa":false}}"#
            )
        );
        assert_eq!(serde_json::from_str::<Check>(&json).unwrap(), check);
        // Con campos de menos valen los de fábrica; una que no se entiende
        // (otra condición, un tipo equivocado) se descarta sin llevarse a
        // las demás por delante.
        let text = format!(
            r#"{{"checks":[
                {{"id":"{id}","orden":"true"}},
                {{"id":"{id}","orden":"true","buena_si":"expresion_regular"}},
                {{"orden":"true","cada":"mucho"}},
                "esto no es una comprobación",
                {json}
            ]}}"#
        );
        let holder: Holder = serde_json::from_str(&text).unwrap();
        assert_eq!(holder.checks.len(), 2);
        let first = &holder.checks[0];
        assert_eq!(
            (first.every, first.timeout, first.failures, first.enabled),
            (DEFAULT_EVERY, DEFAULT_TIMEOUT, DEFAULT_FAILURES, true)
        );
        assert_eq!((first.pass, first.folder), (Pass::ExitZero, None));
        assert_eq!(holder.checks[1], check);
        // Y si no es una lista, no hay ninguna.
        let holder: Holder = serde_json::from_str(r#"{"checks":{"a":1}}"#).unwrap();
        assert!(holder.checks.is_empty());
    }

    #[test]
    fn server_output_is_bounded_and_shown_as_plain_text() {
        assert_eq!(shown_output("inactive\r\n"), "inactive");
        // Las secuencias de escape no se interpretan: se ven.
        assert_eq!(
            shown_output("\u{1b}[31mrojo\u{1b}[0m\u{7}\tfin\n\n"),
            "·[31mrojo·[0m·\tfin"
        );
        let long = "ñ".repeat(MAX_SHOWN + 500);
        let shown = shown_output(&long);
        assert_eq!(shown.chars().count(), MAX_SHOWN + 1);
        assert!(shown.ends_with('…'));
        // Bytes que no son UTF-8 llegan con el carácter de sustitución.
        let text = String::from_utf8_lossy(b"caf\xe9\n").into_owned();
        assert_eq!(shown_output(&text), "caf\u{fffd}");
        assert_eq!(every_label(300), "5 min");
        assert_eq!(every_label(45), "45 s");
        assert_eq!(every_label(90), "90 s");
    }

    #[test]
    fn the_guard_is_safe_for_any_login_shell() {
        let script = GUARD
            .strip_prefix("exec sh -c '")
            .and_then(|rest| rest.strip_suffix('\''))
            .expect("un solo argumento entre comillas simples");
        // Dentro de las comillas simples no hay nada que alguna shell de
        // entrada (bash, zsh, fish, csh…) trate de forma especial.
        assert!(!script.contains('\'') && !script.contains('\\'));
        assert!(!script.contains('\n') && !script.contains('!'));
    }

    #[test]
    fn checks_sync_between_my_devices_and_never_travel_in_shared_folders() {
        use std::path::Path;

        use crate::model::{Folder, Session, Tree};
        use crate::sync::{self, Keyring, SyncConfig, SyncState};
        use crate::theme::Settings;

        let mut tree = Tree::default();
        let folder = tree.add_folder(None, "Producción");
        tree.upsert_session(
            Some(folder),
            Session {
                name: "web01".into(),
                host: "web01.interno".into(),
                username: "deploy".into(),
                ..Default::default()
            },
        );
        let check = Check {
            name: "nginx".into(),
            command: "systemctl is-active nginx-de-prueba".into(),
            ..Check::new(Some(folder))
        };

        // Entre los equipos del usuario viajan con los ajustes del panel,
        // que no son de los propios de cada máquina.
        assert!(!sync::LOCAL_SETTINGS.contains(&"panel_estado"));
        let place = tempfile::tempdir().unwrap();
        let device = |name: &str| {
            let config = SyncConfig {
                enabled: true,
                folder: place.path().display().to_string(),
                name: name.into(),
                ..Default::default()
            };
            (tempfile::tempdir().unwrap(), config, Keyring::new("clave"))
        };
        let (desk, desk_config, mut desk_keys) = device("sobremesa");
        let (laptop, laptop_config, mut laptop_keys) = device("portátil");
        let round = |home: &Path, config: &SyncConfig, keys: &mut Keyring| {
            let out = sync::sync_once(home, config, &mut SyncState::load(home), keys).unwrap();
            assert!(out.conflicts.is_empty(), "{:?}", out.conflicts);
            out
        };
        tree.save(&desk.path().join("sessions.json")).unwrap();
        let mut settings = Settings::default();
        settings.dashboard.checks.push(check.clone());
        settings.save(&desk.path().join("settings.json")).unwrap();
        round(desk.path(), &desk_config, &mut desk_keys);
        let out = round(laptop.path(), &laptop_config, &mut laptop_keys);
        assert!(out.applied.settings);
        let mut received = Settings::load(&laptop.path().join("settings.json"));
        assert_eq!(received.dashboard.checks, std::slice::from_ref(&check));
        // Y lo que se cambie en el otro vuelve.
        received.dashboard.checks[0].every = 60;
        received.save(&laptop.path().join("settings.json")).unwrap();
        round(laptop.path(), &laptop_config, &mut laptop_keys);
        round(desk.path(), &desk_config, &mut desk_keys);
        let back = Settings::load(&desk.path().join("settings.json"));
        assert_eq!(back.dashboard.checks[0].every, 60);

        // A los compañeros solo va la carpeta: ni el panel ni sus
        // comprobaciones…
        let export = crate::share::export(&tree, folder).unwrap().unwrap();
        let published = serde_json::to_string(&export.folder).unwrap();
        assert!(published.contains("web01.interno"), "{published}");
        assert!(!published.contains("nginx-de-prueba"), "{published}");
        // …y una publicación que las traiga (en la carpeta o en un equipo)
        // no las cuela: no hay dónde ponerlas.
        let mut json = serde_json::to_value(&export.folder).unwrap();
        let foreign = serde_json::json!([{"orden": "rm -rf /tmp/nginx-de-prueba"}]);
        json["comprobaciones"] = foreign.clone();
        json["panel_estado"] = serde_json::json!({ "comprobaciones": foreign });
        for node in json["children"].as_array_mut().unwrap() {
            node["comprobaciones"] = foreign.clone();
        }
        let mut arrived: Folder = serde_json::from_value(json).unwrap();
        crate::share::clean(&mut arrived).unwrap();
        let kept = serde_json::to_string(&arrived).unwrap();
        assert!(kept.contains("web01.interno") && !kept.contains("nginx-de-prueba"));
    }

    #[test]
    fn the_examples_are_valid_and_run_inside_the_host() {
        let folder = Uuid::new_v4();
        let examples = examples(Some(folder));
        assert_eq!(examples.len(), 3);
        let mut ids = BTreeSet::new();
        for (label, check) in &examples {
            assert!(!label.is_empty());
            assert_eq!(check.problem(), None, "{label}");
            assert_eq!(check.folder, Some(folder));
            assert!(ids.insert(check.id), "cada una, su identificador");
            let mut clean = check.clone();
            clean.sanitize();
            assert_eq!(&clean, check, "{label}: ya dentro de sus límites");
            assert_eq!(
                (check.every, check.failures, check.enabled),
                (DEFAULT_EVERY, DEFAULT_FAILURES, true)
            );
            // Miran dentro del equipo: nada que recorra la red.
            for tool in ["nmap", "nc ", "ping", "curl", "/dev/tcp"] {
                assert!(!check.command.contains(tool), "{label}: {}", check.command);
            }
        }
        assert_eq!(
            examples[2].1.condition_label(),
            "el primer número de la salida es menor que 90"
        );
        assert_eq!(examples[0].1.condition_label(), "el código de salida es 0");
    }
}
