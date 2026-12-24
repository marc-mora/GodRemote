//! Diagnóstico de conexión: recorre, paso a paso, lo que hace una conexión
//! (configuración, DNS, TCP, proxy, saltos, saludo SSH, clave del servidor,
//! autenticación, canal…) y dice dónde falla, qué suele significar y qué
//! probar, como un `ssh -vvv` legible. El informe se puede copiar o exportar
//! para adjuntarlo a una incidencia: nunca lleva contraseñas, claves, frases
//! de paso ni códigos, y si se pide, tampoco nombres ni direcciones.
//!
//! Se usa la misma lógica que al conectar (`ssh`, `proxy`, `trust`,
//! `known_hosts`, saltos), con ganchos que dejan ver cada paso. Solo se
//! prueba la dirección y el puerto configurados del equipo y los de sus
//! saltos: nada de recorrer puertos ni redes.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::i18n::{decimal, tr};
use crate::model::{AuthMethod, FtpSecurity, Protocol, Session};
use crate::ssh::{Credentials, Prompter, Waker};
use crate::trf;

#[cfg(feature = "ftp")]
mod ftp;
mod network;
mod probes;
mod redact;
#[cfg(test)]
mod tests;

pub use crate::mask::Kind;
pub use network::Probe;
pub use redact::Redactor;

/// Marcas (invisibles) de un dato variable dentro de un texto del informe
/// (las mismas que entiende [`crate::mask`]).
const OPEN: char = crate::mask::OPEN;
const CLOSE: char = crate::mask::CLOSE;

/// Marca un dato variable (un nombre, una dirección, un usuario, una ruta,
/// un mensaje de error…) dentro de un texto del informe. Al ocultar nombres,
/// los nombres sueltos solo se buscan en lo marcado, para no confundirlos
/// con las palabras del propio informe. Las marcas no se ven: [`plain`] las
/// quita.
pub fn v(value: impl std::fmt::Display) -> String {
    format!("{OPEN}{value}{CLOSE}")
}

/// Un texto del informe tal como se lee (sin las marcas de [`v`]).
pub fn plain(text: &str) -> String {
    text.replace([OPEN, CLOSE], "")
}

/// Cómo ha ido un paso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// En marcha.
    Running,
    Ok,
    /// Funciona, pero hay algo que conviene mirar.
    Warn,
    Fail,
    /// No se ha probado (lo impide un paso anterior o no se ha pedido).
    Skipped,
    /// Solo información.
    Info,
}

impl Status {
    /// Marca del paso, en la ventana y en el informe.
    pub fn icon(self) -> &'static str {
        match self {
            Status::Running => "…",
            Status::Ok => "✔",
            Status::Warn => "⚠",
            Status::Fail => "✖",
            Status::Skipped => "–",
            Status::Info => "ℹ",
        }
    }
}

/// Un paso del diagnóstico.
#[derive(Debug, Clone)]
pub struct Step {
    pub title: String,
    pub status: Status,
    /// Lo que ha tardado (los pasos de solo información no llevan).
    pub elapsed: Option<Duration>,
    /// Lo que se ha visto, un dato por línea.
    pub lines: Vec<String>,
    /// Textos del propio servidor (su presentación, lo primero que envía):
    /// pueden llevar su nombre, así que no van al informe cuando se ocultan
    /// nombres y direcciones.
    pub server_text: Vec<String>,
    /// Si falla o avisa: qué suele significar…
    pub meaning: Option<String>,
    /// …y qué probar.
    pub advice: Option<String>,
}

/// Pasos de un tramo del camino: la configuración, cada salto, el destino.
#[derive(Debug, Clone)]
pub struct Section {
    pub title: String,
    pub steps: Vec<Step>,
}

/// El resultado del diagnóstico, tal como va (se rellena en marcha).
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// El equipo diagnosticado: «nombre (protocolo)».
    pub target: String,
    pub auth_tested: bool,
    /// Cuándo se hizo, en hora local.
    pub date: String,
    pub sections: Vec<Section>,
    pub finished: bool,
    /// Conclusión, al terminar.
    pub verdict: Option<(Status, String)>,
    /// Lo que se oculta al pedirlo (además de toda dirección IP).
    pub private: Vec<(Kind, String)>,
}

impl Report {
    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        self.sections
            .iter()
            .flat_map(|section| section.steps.iter())
    }

    /// El primer paso con ese título (para las pruebas y la conclusión).
    pub fn step(&self, title: &str) -> Option<&Step> {
        self.steps().find(|step| plain(&step.title) == title)
    }

    /// El informe en texto, para copiarlo o guardarlo. Con `hide`, nombres
    /// de equipos, direcciones, usuarios, carpetas y rutas personales pasan
    /// a ser marcadores (`equipo-1`, `ip-1`…) y se omiten los textos del
    /// servidor.
    pub fn text(&self, hide: bool) -> String {
        let mut redactor = hide.then(|| Redactor::new(&self.private));
        let mut clean = |text: &str| match &mut redactor {
            Some(redactor) => redactor.apply(text),
            None => plain(text),
        };
        let mut out = String::new();
        let title = tr("Diagnóstico de conexión de GodRemote");
        out.push_str(title);
        out.push('\n');
        out.push_str(&"=".repeat(title.chars().count()));
        out.push('\n');
        out.push_str(&crate::launch::version());
        out.push('\n');
        out.push_str(&trf!("Sistema: {os}", os = os_description()));
        out.push('\n');
        out.push_str(&trf!("Fecha: {date}", date = self.date));
        out.push('\n');
        out.push_str(&trf!("Equipo: {target}", target = clean(&self.target)));
        out.push('\n');
        out.push_str(if self.auth_tested {
            tr("Autenticación: probada")
        } else {
            tr("Autenticación: no probada")
        });
        out.push('\n');
        if hide {
            out.push_str(tr(
                "Nombres de equipos, direcciones, usuarios y rutas personales: ocultos",
            ));
            out.push('\n');
        }
        for section in &self.sections {
            out.push_str(&format!("\n== {} ==\n", clean(&section.title)));
            for step in &section.steps {
                out.push_str(&format!("{} {}", step.status.icon(), clean(&step.title)));
                if let Some(elapsed) = step.elapsed {
                    out.push_str(&format!(" · {}", duration_text(elapsed)));
                }
                out.push('\n');
                for line in &step.lines {
                    out.push_str(&format!("    {}\n", clean(line)));
                }
                if hide {
                    if !step.server_text.is_empty() {
                        out.push_str(&format!("    {}\n", tr("(texto del servidor omitido)")));
                    }
                } else {
                    for line in &step.server_text {
                        out.push_str(&format!("    > {}\n", plain(line)));
                    }
                }
                if let Some(meaning) = &step.meaning {
                    let text = trf!("Qué suele significar: {text}", text = meaning);
                    out.push_str(&format!("    {}\n", clean(&text)));
                }
                if let Some(advice) = &step.advice {
                    let text = trf!("Qué probar: {text}", text = advice);
                    out.push_str(&format!("    {}\n", clean(&text)));
                }
            }
        }
        out.push('\n');
        match &self.verdict {
            Some((status, text)) => out.push_str(&trf!(
                "Resultado: {icon} {text}",
                icon = status.icon(),
                text = clean(text)
            )),
            None => out.push_str(tr("Resultado: sin terminar")),
        }
        out.push('\n');
        out
    }
}

/// De qué carpeta sale cada valor heredado (`None`: es del propio equipo).
#[derive(Debug, Clone, Default)]
pub struct Origins {
    pub username: Option<String>,
    pub auth: Option<String>,
    pub jumps: Option<String>,
}

/// Lo que hay que diagnosticar y con qué.
#[derive(Clone)]
pub struct Plan {
    /// El equipo, con lo que hereda de sus carpetas.
    pub session: Session,
    /// Sus secretos del baúl (no salen nunca al informe).
    pub creds: Credentials,
    /// Sus saltos, en orden (el primero es el más cercano), con los suyos.
    pub hops: Vec<(Session, Credentials)>,
    /// El camino de saltos no se puede montar (bucle, salto borrado…).
    pub route_error: Option<String>,
    /// Probar también la autenticación (puede pedir un segundo factor o
    /// contar como un intento fallido).
    pub test_auth: bool,
    pub origins: Origins,
    /// Un equipo RDP se abriría con el cliente integrado.
    pub embedded_rdp: bool,
    /// Nombre de la credencial guardada del baúl de la que sale la
    /// contraseña (o la passphrase), si el equipo usa una y se ha podido
    /// leer (con el baúl bloqueado, o si ya no existe, no).
    pub credential: Option<String>,
}

impl Plan {
    pub fn new(session: Session, creds: Credentials) -> Self {
        Self {
            session,
            creds,
            hops: vec![],
            route_error: None,
            test_auth: false,
            origins: Origins::default(),
            embedded_rdp: crate::HAS_EMBEDDED_RDP,
            credential: None,
        }
    }
}

/// Diagnóstico terminado.
pub struct Outcome {
    pub report: Report,
    /// Secretos que el usuario pidió guardar y que han valido.
    pub to_save: Vec<(String, String)>,
}

/// Diagnóstico en marcha, en segundo plano.
pub struct Diagnosis {
    report: Arc<Mutex<Report>>,
    to_save: Arc<Mutex<Vec<(String, String)>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Diagnosis {
    /// Cómo va.
    pub fn report(&self) -> Report {
        lock(&self.report).clone()
    }

    pub fn is_finished(&self) -> bool {
        lock(&self.report).finished
    }

    /// Los secretos validados que hay que guardar en el baúl (una vez).
    pub fn take_secrets(&self) -> Vec<(String, String)> {
        std::mem::take(&mut *lock(&self.to_save))
    }

    /// Lo detiene: lo que estuviera en marcha queda como no probado.
    pub fn cancel(&self) {
        self.task.abort();
        let mut report = lock(&self.report);
        if report.finished {
            return;
        }
        for step in report.sections.iter_mut().flat_map(|s| s.steps.iter_mut()) {
            if step.status == Status::Running {
                step.status = Status::Skipped;
                step.lines.push(tr("Detenido").into());
            }
        }
        report.verdict = Some((Status::Skipped, tr("Diagnóstico detenido").into()));
        report.finished = true;
    }
}

impl Drop for Diagnosis {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Lanza el diagnóstico en segundo plano.
pub fn start(rt: &tokio::runtime::Handle, plan: Plan, prompter: Prompter) -> Diagnosis {
    let report = Arc::new(Mutex::new(Report::new(&plan)));
    let to_save = Arc::new(Mutex::new(vec![]));
    let recorder = Recorder::new(&plan, report.clone(), to_save.clone(), prompter.waker());
    let task = rt.spawn(async move {
        diagnose(&plan, &prompter, &recorder).await;
    });
    Diagnosis {
        report,
        to_save,
        task,
    }
}

/// Hace el diagnóstico entero y devuelve el resultado.
pub async fn run(plan: Plan, prompter: &Prompter) -> Outcome {
    let report = Arc::new(Mutex::new(Report::new(&plan)));
    let to_save = Arc::new(Mutex::new(vec![]));
    let recorder = Recorder::new(&plan, report.clone(), to_save.clone(), prompter.waker());
    diagnose(&plan, prompter, &recorder).await;
    let report = lock(&report).clone();
    let to_save = std::mem::take(&mut *lock(&to_save));
    Outcome { report, to_save }
}

impl Report {
    fn new(plan: &Plan) -> Self {
        let session = &plan.session;
        let mut private = vec![];
        let mut add = |kind: Kind, value: &str| {
            if !value.trim().is_empty() {
                private.push((kind, value.trim().to_string()));
            }
        };
        for hop in plan.hops.iter().map(|(hop, _)| hop).chain([session]) {
            add(Kind::Host, &hop.host);
            add(Kind::Host, &hop.name);
            add(Kind::User, &hop.username);
            add(Kind::Host, &hop.rdp.domain);
            // Las entradas de los gestores de contraseñas (su identificador
            // no sale nunca: véase `Recorder::new`).
            if let Some(entry) = &hop.bitwarden {
                add(Kind::Entry, &entry.name);
            }
            if let Some(entry) = &hop.keepass {
                add(Kind::Entry, &entry.path);
                add(Kind::Path, &entry.file);
                add(Kind::Path, &entry.key_file);
            }
            for path in [&hop.key_path, &hop.cert_path] {
                add(Kind::Path, path);
                if !path.trim().is_empty() {
                    add(
                        Kind::Path,
                        &crate::paths::expand_tilde(path).display().to_string(),
                    );
                }
            }
        }
        // El nombre de la credencial guardada (su secreto no sale nunca).
        if let Some(name) = &plan.credential {
            add(Kind::Entry, name);
        }
        if let Some(proxy) = crate::proxy::current() {
            add(Kind::Host, &proxy.settings.host);
            add(Kind::User, &proxy.settings.username);
        }
        for folder in [
            &plan.origins.username,
            &plan.origins.auth,
            &plan.origins.jumps,
        ]
        .into_iter()
        .flatten()
        {
            add(Kind::Folder, folder);
        }
        // Las rutas de este equipo (con el nombre del usuario dentro).
        let home = crate::paths::home_dir();
        for path in [
            home.clone(),
            crate::paths::data_dir(),
            crate::paths::known_hosts_file(),
            crate::paths::tls_known_hosts_file(),
        ] {
            add(Kind::Path, &path.display().to_string());
        }
        if let Some(name) = home.file_name() {
            add(Kind::User, &name.to_string_lossy());
        }
        Self {
            target: format!(
                "{} ({})",
                v(session.display_name()),
                session.protocol.label()
            ),
            auth_tested: plan.test_auth && tests_auth(session.protocol),
            date: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            sections: vec![],
            finished: false,
            verdict: None,
            private,
        }
    }
}

/// `true` si el diagnóstico de ese protocolo sabe probar también la
/// autenticación (SSH y SFTP; FTP en la edición completa).
pub fn tests_auth(protocol: Protocol) -> bool {
    protocol.is_ssh() || (protocol == Protocol::Ftp && crate::HAS_FTP)
}

/// Lo que ha tardado algo, para leerlo: «35 ms», «2,4 s».
pub fn duration_text(elapsed: Duration) -> String {
    if elapsed < Duration::from_secs(1) {
        trf!("{n} ms", n = elapsed.as_millis())
    } else {
        trf!("{n} s", n = decimal(elapsed.as_secs_f64(), 1))
    }
}

/// El sistema operativo de este equipo, para el informe.
fn os_description() -> String {
    let base = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
    #[cfg(target_os = "linux")]
    if let Ok(text) = std::fs::read_to_string("/etc/os-release")
        && let Some(name) = text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))
    {
        let name: String = name
            .trim_matches('"')
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        return format!("{base} ({name})");
    }
    base
}

/// Cómo acaba un paso.
struct Done {
    status: Status,
    lines: Vec<String>,
    server_text: Vec<String>,
    meaning: Option<String>,
    advice: Option<String>,
}

impl Done {
    fn new(status: Status) -> Self {
        Self {
            status,
            lines: vec![],
            server_text: vec![],
            meaning: None,
            advice: None,
        }
    }

    fn line(mut self, line: impl Into<String>) -> Self {
        self.lines.push(line.into());
        self
    }

    fn lines(mut self, lines: impl IntoIterator<Item = String>) -> Self {
        self.lines.extend(lines);
        self
    }

    fn server(mut self, text: impl IntoIterator<Item = String>) -> Self {
        self.server_text.extend(text);
        self
    }

    /// Qué suele significar y qué probar.
    fn hint(mut self, meaning: &str, advice: &str) -> Self {
        self.meaning = Some(meaning.to_string());
        self.advice = Some(advice.to_string());
        self
    }
}

/// Un paso en marcha.
#[derive(Clone, Copy)]
struct Open {
    section: usize,
    index: usize,
    started: Instant,
}

/// Va apuntando los pasos en el informe compartido con la ventana.
struct Recorder {
    report: Arc<Mutex<Report>>,
    to_save: Arc<Mutex<Vec<(String, String)>>>,
    waker: Waker,
    /// Secretos conocidos: si alguno apareciera en un texto (un servidor
    /// que lo repite en un mensaje…), se tapa antes de apuntarlo.
    secrets: Vec<String>,
}

impl Recorder {
    fn new(
        plan: &Plan,
        report: Arc<Mutex<Report>>,
        to_save: Arc<Mutex<Vec<(String, String)>>>,
        waker: Waker,
    ) -> Self {
        let mut secrets = vec![];
        for creds in plan.hops.iter().map(|(_, c)| c).chain([&plan.creds]) {
            secrets.extend(creds.password.clone());
            secrets.extend(creds.passphrase.clone());
            // El texto de una clave privada pegada no sale nunca.
            secrets.extend(creds.private_key.clone());
        }
        // El identificador de la entrada de KeePass o de Bitwarden no dice
        // nada a quien lee el informe: no sale nunca.
        for session in plan.hops.iter().map(|(s, _)| s).chain([&plan.session]) {
            for entry in [
                session.bitwarden.as_ref().map(|r| r.item),
                session.keepass.as_ref().map(|r| r.entry),
            ]
            .into_iter()
            .flatten()
            .filter(|id| !id.is_nil())
            {
                secrets.push(entry.to_string());
            }
        }
        if let Some(proxy) = crate::proxy::current() {
            secrets.extend(proxy.password.clone());
        }
        // Los cortos taparían palabras sueltas.
        secrets.retain(|s| s.chars().count() >= 4);
        Self {
            report,
            to_save,
            waker,
            secrets,
        }
    }

    fn update(&self, change: impl FnOnce(&mut Report)) {
        change(&mut lock(&self.report));
        (self.waker)();
    }

    fn scrub(&self, text: String) -> String {
        let mut text = text;
        for secret in &self.secrets {
            if text.contains(secret.as_str()) {
                text = text.replace(secret.as_str(), "••••");
            }
        }
        text
    }

    fn section(&self, title: String) {
        let title = self.scrub(title);
        self.update(|report| {
            report.sections.push(Section {
                title,
                steps: vec![],
            })
        });
    }

    fn begin(&self, title: impl Into<String>) -> Open {
        let title = self.scrub(title.into());
        let mut open = Open {
            section: 0,
            index: 0,
            started: Instant::now(),
        };
        self.update(|report| {
            if report.sections.is_empty() {
                report.sections.push(Section {
                    title: String::new(),
                    steps: vec![],
                });
            }
            open.section = report.sections.len() - 1;
            let steps = &mut report.sections[open.section].steps;
            open.index = steps.len();
            steps.push(Step {
                title,
                status: Status::Running,
                elapsed: None,
                lines: vec![],
                server_text: vec![],
                meaning: None,
                advice: None,
            });
        });
        open
    }

    /// Una línea más en un paso en marcha (lo que va contando).
    fn progress(&self, open: Open, line: String) {
        let line = self.scrub(line);
        self.update(|report| {
            if let Some(step) = report.sections[open.section].steps.get_mut(open.index) {
                step.lines.push(line);
            }
        });
    }

    fn end(&self, open: Open, done: Done) {
        self.finish(open, done, Some(open.started.elapsed()));
    }

    fn finish(&self, open: Open, done: Done, elapsed: Option<Duration>) {
        let lines: Vec<String> = done.lines.into_iter().map(|l| self.scrub(l)).collect();
        let server_text: Vec<String> = done
            .server_text
            .into_iter()
            .map(|l| self.scrub(l))
            .collect();
        let meaning = done.meaning.map(|m| self.scrub(m));
        let advice = done.advice.map(|a| self.scrub(a));
        self.update(|report| {
            if let Some(step) = report.sections[open.section].steps.get_mut(open.index) {
                step.status = done.status;
                step.elapsed = elapsed;
                step.lines.extend(lines);
                step.server_text.extend(server_text);
                step.meaning = meaning;
                step.advice = advice;
            }
        });
    }

    /// Un paso que no lleva tiempo (información, o algo que no se prueba).
    fn note(&self, title: impl Into<String>, done: Done) {
        let open = self.begin(title);
        self.finish(open, done, None);
    }

    fn private(&self, kind: Kind, value: &str) {
        if !value.trim().is_empty() {
            let value = value.trim().to_string();
            self.update(|report| report.private.push((kind, value)));
        }
    }

    fn save(&self, secrets: Vec<(String, String)>) {
        if !secrets.is_empty() {
            lock(&self.to_save).extend(secrets);
            (self.waker)();
        }
    }
}

/// El diagnóstico entero: la configuración y, según el protocolo, cada paso.
async fn diagnose(plan: &Plan, prompter: &Prompter, rec: &Recorder) {
    configuration(plan, rec);
    if let Some(error) = &plan.route_error {
        rec.note(
            tr("Saltos"),
            Done::new(Status::Fail).line(v(error)).hint(
                tr("El camino de saltos de este equipo no se puede montar."),
                tr("Edita el equipo (o su carpeta) y revisa la lista de saltos."),
            ),
        );
    } else if plan.session.protocol == Protocol::Serial {
        probes::serial(&plan.session, rec).await;
    } else {
        network::run(plan, prompter, rec).await;
    }
    rec.update(|report| {
        report.verdict = Some(verdict(report));
        report.finished = true;
    });
}

/// La conclusión: el primer paso que falla o, si no, cómo ha ido.
fn verdict(report: &Report) -> (Status, String) {
    for section in &report.sections {
        if let Some(step) = section.steps.iter().find(|s| s.status == Status::Fail) {
            return (
                Status::Fail,
                if section.title.is_empty() {
                    trf!("Falla en «{step}»", step = step.title)
                } else {
                    trf!(
                        "Falla en «{step}» ({section})",
                        step = step.title,
                        section = section.title
                    )
                },
            );
        }
    }
    if report.steps().any(|s| s.status == Status::Warn) {
        return (
            Status::Warn,
            tr("Se llega al equipo, pero hay avisos: revísalos arriba").into(),
        );
    }
    let untested = report
        .steps()
        .any(|s| s.status == Status::Skipped && s.title == tr("Autenticación"));
    if untested {
        (
            Status::Ok,
            tr("Se llega al servidor; la autenticación no se ha probado").into(),
        )
    } else {
        (Status::Ok, tr("Todo correcto").into())
    }
}

/// «nombre (host:puerto)», o solo «host:puerto» si no tiene otro nombre
/// (marcado como dato variable).
fn describe(session: &Session) -> String {
    let address = format!("{}:{}", session.host.trim(), session.port);
    let name = session.name.trim();
    if name.is_empty() || name == session.host.trim() {
        v(address)
    } else {
        v(format!("{name} ({address})"))
    }
}

/// El primer paso: la configuración tal como se va a usar, y de dónde sale
/// cada valor heredado.
fn configuration(plan: &Plan, rec: &Recorder) {
    rec.section(tr("Configuración").into());
    let session = &plan.session;
    let mut done = Done::new(Status::Info).line(trf!(
        "Protocolo: {protocol}",
        protocol = session.protocol.label()
    ));
    if session.protocol == Protocol::Serial {
        done = done.line(trf!("Puerto serie: {target}", target = session.target()));
        if let Err(error) = session.validate() {
            done.status = Status::Fail;
            done = done.line(v(error));
        }
        rec.note(tr("Configuración resuelta"), done);
        return;
    }
    done = done
        .line(trf!("Dirección: {host}", host = v(session.host.trim())))
        .line(trf!("Puerto: {port}", port = session.port));
    let manager = Manager::of(session);
    let anonymous_ftp = session.protocol == Protocol::Ftp && is_anonymous_ftp(session);
    let uses_user = session.protocol.is_ssh()
        || session.protocol == Protocol::Rdp
        || session.protocol == Protocol::Ftp;
    if anonymous_ftp {
        done = done.line(tr("Usuario: anonymous (entrada anónima)"));
    } else if uses_user {
        let user = session.username.trim();
        let empty = user.is_empty();
        let user = v(user);
        done = done.line(match (&plan.origins.username, empty) {
            (_, true) if manager == Some(Manager::KeePass) => {
                tr("Usuario: el de la entrada de KeePass").into()
            }
            (_, true) if manager == Some(Manager::Bitwarden) => {
                tr("Usuario: el de la entrada de Bitwarden").into()
            }
            (_, true) => tr("Usuario: ninguno").into(),
            (Some(folder), false) => {
                trf!(
                    "Usuario: {user} (de la carpeta «{folder}»)",
                    user,
                    folder = v(folder)
                )
            }
            (None, false) => trf!("Usuario: {user}", user),
        });
        if empty && manager.is_none() && session.protocol.is_ssh() {
            done.status = Status::Warn;
            done = done.hint(
                tr("El equipo no tiene usuario: el servidor no sabrá con quién entras."),
                tr("Indica el usuario en la ficha del equipo o en su carpeta."),
            );
        }
    }
    if session.protocol.is_ssh() {
        let method = session.auth.label();
        done = done.line(match &plan.origins.auth {
            Some(folder) => trf!(
                "Autenticación: {method} (de la carpeta «{folder}»)",
                method,
                folder = v(folder)
            ),
            None => trf!("Autenticación: {method}", method),
        });
        match session.auth {
            AuthMethod::Key => {
                // Una clave pegada no tiene ruta: se dice de qué credencial
                // del baúl sale (su texto no sale nunca en el informe).
                done = done.line(if session.key_credential.is_some() {
                    match &plan.credential {
                        Some(name) => trf!(
                            "Clave privada: pegada en el baúl, en la credencial «{name}»",
                            name = v(name)
                        ),
                        None => tr("Clave privada: pegada en el baúl").to_string(),
                    }
                } else if plan.creds.private_key.is_some() {
                    tr("Clave privada: pegada en la ficha (conexión temporal)").to_string()
                } else {
                    trf!("Clave privada: {path}", path = v(session.key_path.trim()))
                });
                if !session.cert_path.trim().is_empty() {
                    done = done.line(trf!(
                        "Certificado: {path}",
                        path = v(session.cert_path.trim())
                    ));
                }
                done = done.line(match manager {
                    Some(Manager::KeePass) => tr("Passphrase: de KeePass").to_string(),
                    Some(Manager::Bitwarden) => tr("Passphrase: de Bitwarden").to_string(),
                    None if session.key_credential.is_some() || session.credential.is_some() => {
                        credential_line(plan, true)
                    }
                    None if typed(plan, |s| &s.passphrase) => {
                        tr("Passphrase: escrita en la ficha (conexión temporal)").to_string()
                    }
                    None if plan.creds.passphrase.is_some() => {
                        tr("Passphrase: guardada en el baúl").to_string()
                    }
                    None => tr("Passphrase: no guardada (se preguntará si la clave la tiene)")
                        .to_string(),
                });
            }
            AuthMethod::Password => done = done.line(password_line(manager, plan)),
            AuthMethod::Agent => {}
        }
        if session.totp_autofill && plan.creds.totp.is_some() {
            done = done.line(tr("Segundo factor: el código TOTP se rellena solo"));
        } else if session.auth != AuthMethod::Agent {
            // El TOTP de la entrada, si la trae (y el equipo no tiene el suyo).
            match manager {
                Some(Manager::KeePass) if session.keepass.as_ref().is_some_and(|r| !r.no_totp) => {
                    done = done.line(tr(
                        "Segundo factor: el TOTP de la entrada de KeePass, si lo trae",
                    ));
                }
                Some(Manager::Bitwarden)
                    if session.bitwarden.as_ref().is_some_and(|r| !r.no_totp) =>
                {
                    done = done.line(tr(
                        "Segundo factor: el TOTP de la entrada de Bitwarden, si lo trae",
                    ));
                }
                _ => {}
            }
        }
        if crate::old_algorithms::allowed(session) {
            done = done.line(if crate::HAS_OLD_ALGORITHMS {
                tr("Algoritmos SSH antiguos: permitidos")
            } else {
                tr("Algoritmos SSH antiguos: permitidos, pero esta edición no los lleva")
            });
        }
    } else if matches!(session.protocol, Protocol::Vnc | Protocol::Rdp) {
        done = done.line(password_line(manager, plan));
    } else if session.protocol == Protocol::Ftp {
        done = done.line(trf!(
            "Cifrado: {security}",
            security = tr(session.ftp.security.label())
        ));
        if anonymous_ftp {
            done = done.line(tr("Contraseña: ninguna (entrada anónima)"));
        } else {
            done = done.line(password_line(manager, plan));
            if session.ftp.security == FtpSecurity::Plain && session.ftp.plain_ok {
                done = done.line(tr(
                    "Aviso antes de enviar la contraseña sin cifrar: desactivado para este equipo",
                ));
            }
        }
    }
    if session.protocol == Protocol::Rdp {
        done = done.line(if plan.embedded_rdp {
            tr("Cliente: el RDP integrado")
        } else {
            tr("Cliente: el RDP externo del sistema")
        });
    }
    let names: Vec<String> = plan.hops.iter().map(|(hop, _)| describe(hop)).collect();
    done = done.line(match (&plan.origins.jumps, names.is_empty()) {
        (_, true) => tr("Saltos: ninguno (conexión directa)").into(),
        (Some(folder), false) => trf!(
            "Saltos: {path} (de la carpeta «{folder}»)",
            path = names.join(" ➡ "),
            folder = v(folder)
        ),
        (None, false) => trf!("Saltos: {path}", path = names.join(" ➡ ")),
    });
    // El proxy solo vale para la primera conexión: el primer salto o, sin
    // saltos, el propio equipo.
    let first = plan.hops.first().map(|(hop, _)| hop).unwrap_or(session);
    let external_rdp = session.protocol == Protocol::Rdp && !plan.embedded_rdp;
    done = done.line(proxy_line(first, external_rdp));
    if let Err(error) = session.validate() {
        done.status = Status::Fail;
        done = done.line(v(error));
    }
    rec.note(tr("Configuración resuelta"), done);
}

/// El gestor de contraseñas del que salen las credenciales del equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Manager {
    KeePass,
    Bitwarden,
}

impl Manager {
    fn of(session: &Session) -> Option<Self> {
        if session.bitwarden.is_some() {
            Some(Manager::Bitwarden)
        } else if session.keepass.is_some() {
            Some(Manager::KeePass)
        } else {
            None
        }
    }
}

/// `true` si ese secreto es el que se escribió en la ficha de una conexión
/// temporal: vive en memoria, no en el baúl.
fn typed(plan: &Plan, secret: impl Fn(&crate::temporary::Secrets) -> &String) -> bool {
    let secrets = plan.session.secrets.as_ref();
    secrets.is_some_and(|secrets| !secret(secrets).is_empty())
}

/// De dónde sale la contraseña.
fn password_line(manager: Option<Manager>, plan: &Plan) -> String {
    match manager {
        Some(Manager::KeePass) => tr("Contraseña: de KeePass").into(),
        Some(Manager::Bitwarden) => tr("Contraseña: de Bitwarden").into(),
        None if plan.session.credential.is_some() => credential_line(plan, false),
        None if typed(plan, |s| &s.password) => {
            tr("Contraseña: escrita en la ficha (conexión temporal)").into()
        }
        None if plan.creds.password.is_some() => tr("Contraseña: guardada en el baúl").into(),
        None => tr("Contraseña: no guardada (se preguntará)").into(),
    }
}

/// La contraseña (o la passphrase) sale de una credencial guardada del
/// baúl: su nombre, nunca su secreto.
fn credential_line(plan: &Plan, passphrase: bool) -> String {
    match (&plan.credential, passphrase) {
        (Some(name), false) => trf!(
            "Contraseña: de la credencial «{name}» del baúl",
            name = v(name)
        ),
        (Some(name), true) => trf!(
            "Passphrase: de la credencial «{name}» del baúl",
            name = v(name)
        ),
        (None, false) => tr(
            "Contraseña: de una credencial del baúl que no se puede leer (baúl bloqueado o \
             credencial borrada): se preguntará",
        )
        .into(),
        (None, true) => tr(
            "Passphrase: de una credencial del baúl que no se puede leer (baúl bloqueado o \
             credencial borrada): se preguntará",
        )
        .into(),
    }
}

/// Un equipo FTP que entra como `anonymous`: lo pide, o no tiene usuario
/// (ni una entrada que lo ponga). Como [`crate::ftp::is_anonymous`] tras
/// leer la entrada (que existe solo en la edición completa).
fn is_anonymous_ftp(session: &Session) -> bool {
    session.ftp.anonymous
        || (session.username.trim().is_empty()
            && session.keepass.is_none()
            && session.bitwarden.is_none())
}

/// Si la primera conexión pasa por el proxy de salida, y por qué.
fn proxy_line(first: &Session, external_rdp: bool) -> String {
    let Some(_) = crate::proxy::current() else {
        return tr("Proxy de salida: ninguno").into();
    };
    if external_rdp {
        return tr("Proxy de salida: no lo usa el cliente RDP externo").into();
    }
    if first.bypass_proxy {
        return tr("Proxy de salida: no se usa (el equipo pide conexión directa)").into();
    }
    match crate::proxy::proxy_for(first.host.trim(), false) {
        Some(config) => {
            let settings = &config.settings;
            let mut line = trf!(
                "Proxy de salida: {kind} {proxy} (de ⚙ Ajustes)",
                kind = settings.kind.label(),
                proxy = v(format!("{}:{}", settings.host.trim(), settings.port))
            );
            if !settings.username.trim().is_empty() {
                line.push_str(&trf!(
                    ", usuario {user}",
                    user = v(settings.username.trim())
                ));
            }
            line
        }
        None => tr(
            "Proxy de salida: no se usa para este destino (está entre las excepciones o es \
             este mismo equipo)",
        )
        .into(),
    }
}
