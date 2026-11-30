//! Detalle de los datos de la barra (todos los sistemas de ficheros, los
//! procesos que más gastan, quién está conectado, el uso de cada núcleo…).
//!
//! Se pide al servidor por un canal aparte y solo mientras está abierto el
//! panel que lo enseña. Las órdenes son de salida acotada (`head`), sin
//! `sudo`, y lo que devuelven se analiza aquí sin fiarse de tamaños ni de
//! textos: cada lista tiene un tope y cada texto un largo máximo.

use std::time::Instant;

use super::{Disk, Feed, Raw, clean, cpu_times};

/// Qué detalle se pide al servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DetailKind {
    /// Modelo del procesador, versión del núcleo y direcciones de cada
    /// interfaz.
    System,
    /// Uso de cada núcleo (y la carga, donde no hay `/proc`).
    Cpu,
    /// Todos los sistemas de ficheros montados, con su tipo.
    Disks,
    /// Los procesos que más CPU y más memoria usan.
    Processes,
    /// Quién está conectado (`who`).
    Users,
}

impl DetailKind {
    /// Nombre que lleva la orden en el servidor, para reconocerla en `ps`.
    fn marker(self) -> &'static str {
        match self {
            DetailKind::System => "sistema",
            DetailKind::Cpu => "cpu",
            DetailKind::Disks => "discos",
            DetailKind::Processes => "procesos",
            DetailKind::Users => "usuarios",
        }
    }
}

/// Procesos de cada lista (los que más CPU y los que más memoria usan).
pub const TOP_PROCESSES: usize = 15;
/// Sesiones de usuario que se piden, como mucho.
pub const MAX_LOGINS: usize = 200;
/// Direcciones que se anotan, como mucho.
const MAX_ADDRESSES: usize = 256;
/// Núcleos que se anotan, como mucho.
const MAX_CORES: usize = 1024;
/// Largo máximo de un texto que llega del servidor (órdenes, modelos…).
const MAX_TEXT: usize = 256;
/// Largo máximo de un nombre corto (usuario, terminal, interfaz…).
const MAX_NAME: usize = 64;

/// Modelo del procesador: de `/proc/cpuinfo` en Linux y de `sysctl` en
/// macOS y BSD (la primera línea que salga).
const CPU_MODEL: &str = r#"m=$( (grep "^model name" /proc/cpuinfo | head -n 1 | cut -d: -f2-; sysctl -n machdep.cpu.brand_string; sysctl -n hw.model) 2>/dev/null | head -n 1); echo "cpumodel=$m""#;

/// Orden que se deja ejecutándose en el servidor mientras el panel está
/// abierto. Como la de la barra: una sola línea, sin comillas simples ni
/// barras invertidas, para cualquier shell de entrada.
pub fn detail_command(interval: u32, kind: DetailKind) -> String {
    let interval = interval.clamp(1, 3600);
    let body: Vec<String> = match kind {
        DetailKind::System => vec![
            r#"echo "kver=$(uname -v 2>/dev/null | head -n 1)""#.into(),
            CPU_MODEL.into(),
            // Direcciones con su interfaz: `ip` en Linux, `ifconfig` en los
            // demás (sus líneas se leen enteras: la sangría cuenta).
            r#"if command -v ip >/dev/null 2>&1; then ip -o addr show 2>/dev/null | head -n 256 | while read -r l; do echo "addr=$l"; done; else ifconfig -a 2>/dev/null | head -n 2048 | while IFS= read -r l; do echo "ifc=$l"; done; fi"#.into(),
        ],
        DetailKind::Cpu => vec![
            CPU_MODEL.into(),
            // Una línea por núcleo; sin /proc, al menos la carga de `uptime`.
            r#"if [ -r /proc/stat ]; then head -n 1100 /proc/stat | while read -r k rest; do case $k in cpu) ;; cpu*) echo "core=$k $rest";; *) break;; esac; done; else echo "uptime=$(uptime 2>/dev/null | head -n 1)"; fi"#.into(),
        ],
        DetailKind::Disks => vec![
            // Tipo y opciones de cada montaje: /proc/mounts en Linux y la
            // salida de `mount` en los demás.
            r#"if [ -r /proc/mounts ]; then head -n 4096 /proc/mounts | while read -r d m t o r; do echo "mount=$t $o $m"; done; else mount 2>/dev/null | head -n 4096 | while read -r l; do echo "mnt=$l"; done; fi"#.into(),
            r#"df -Pk 2>/dev/null | head -n 4097 | while read -r l; do echo "disk=$l"; done"#.into(),
        ],
        DetailKind::Processes => vec![
            // Los que más CPU usan y los que más memoria residente, ya
            // ordenados y recortados en el servidor.
            format!(
                r#"ps -A -o pid=,user=,pcpu=,pmem=,rss=,comm= 2>/dev/null | sort -k 3,3nr | head -n {TOP_PROCESSES} | while read -r l; do echo "pcpu=$l"; done"#
            ),
            format!(
                r#"ps -A -o pid=,user=,pcpu=,pmem=,rss=,comm= 2>/dev/null | sort -k 5,5nr | head -n {TOP_PROCESSES} | while read -r l; do echo "pmem=$l"; done"#
            ),
            // Con /proc el total ya lo da la barra.
            r#"if [ ! -d /proc/1 ]; then echo "ptotal=$(ps -A -o pid= 2>/dev/null | wc -l)"; fi"#
                .into(),
        ],
        DetailKind::Users => vec![format!(
            r#"who 2>/dev/null | head -n {MAX_LOGINS} | while read -r l; do echo "who=$l"; done"#
        )],
    };
    let mut script: Vec<String> = vec![
        "export LC_ALL=C".into(),
        format!("detalle={}", kind.marker()),
        "s=1".into(),
        "while :".into(),
        "do echo @@begin".into(),
    ];
    script.extend(body);
    script.extend([
        "echo @@end".to_string(),
        "sleep $s".into(),
        format!("s={interval}"),
        "done".into(),
    ]);
    let script = script.join("; ");
    debug_assert!(!script.contains('\'') && !script.contains('\\'));
    format!("exec sh -c '{script}'")
}

/// Un proceso, como lo cuenta `ps`.
#[derive(Debug, Clone, PartialEq)]
pub struct Process {
    pub pid: u32,
    pub user: String,
    /// Porcentaje de CPU (con varios hilos puede pasar de 100).
    pub cpu: f32,
    /// Porcentaje de la memoria física.
    pub memory: f32,
    /// Memoria residente, en kB.
    pub rss: u64,
    pub command: String,
}

/// Una sesión de usuario, como la cuenta `who`.
#[derive(Debug, Clone, PartialEq)]
pub struct Login {
    pub user: String,
    /// Terminal (`pts/0`, `tty1`, `console`…).
    pub line: String,
    /// Cuándo entró, tal como lo escribe el servidor.
    pub since: String,
    /// Desde dónde (equipo o pantalla), si lo dice.
    pub from: String,
}

/// Una dirección de red de una interfaz.
#[derive(Debug, Clone, PartialEq)]
pub struct Address {
    pub interface: String,
    /// Dirección, con su prefijo si el servidor lo da (`10.0.0.5/24`).
    pub address: String,
    pub ipv6: bool,
    /// Ámbito (`global`, `link`, `host`…), si el servidor lo da.
    pub scope: String,
}

/// Detalle recibido del servidor. Solo se rellena lo del tipo pedido.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Detail {
    /// Modelo del procesador.
    pub cpu_model: String,
    /// Versión completa del núcleo (`uname -v`).
    pub kernel_version: String,
    pub addresses: Vec<Address>,
    /// Uso de cada núcleo, en porcentaje. Vacío hasta la segunda muestra.
    pub cores: Vec<f32>,
    /// Núcleos que da el servidor (aunque aún no se sepa su uso).
    pub core_count: usize,
    /// Carga media a 1, 5 y 15 minutos según `uptime` (sin `/proc`).
    pub load: Option<[f32; 3]>,
    pub disks: Vec<Disk>,
    /// Los que más CPU usan, de más a menos.
    pub by_cpu: Vec<Process>,
    /// Los que más memoria usan, de más a menos.
    pub by_memory: Vec<Process>,
    /// Procesos en total, si el servidor no tiene `/proc`.
    pub process_total: Option<u32>,
    pub logins: Vec<Login>,
}

/// Número positivo y finito, admita coma o punto decimal.
fn number(text: &str) -> Option<f32> {
    text.replace(',', ".")
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
}

/// Una línea de `ps -o pid=,user=,pcpu=,pmem=,rss=,comm=`.
fn parse_process(line: &str) -> Option<Process> {
    let mut fields = line.split_whitespace();
    let pid = fields.next()?.parse().ok()?;
    let user = clean(fields.next()?, MAX_NAME);
    let cpu = number(fields.next()?)?.min(100_000.0);
    let memory = number(fields.next()?)?.min(100.0);
    let rss = fields.next()?.parse().ok()?;
    // La orden puede llevar espacios: es lo que queda.
    let command: Vec<&str> = fields.take(64).collect();
    Some(Process {
        pid,
        user,
        cpu,
        memory,
        rss,
        command: clean(&command.join(" "), MAX_TEXT),
    })
}

/// Una línea de `who`: «ana pts/0 2026-11-30 08:10 (10.0.0.1)» en Linux,
/// «ana ttys000 Nov 30 08:10 (10.0.0.1)» en macOS y BSD.
fn parse_login(line: &str) -> Option<Login> {
    let line = line.trim();
    let (user, rest) = line.split_once(char::is_whitespace)?;
    let rest = rest.trim_start();
    let (tty, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let rest = rest.trim();
    let (since, from) = match rest.rfind('(') {
        Some(open) if rest.ends_with(')') => (rest[..open].trim(), &rest[open + 1..rest.len() - 1]),
        _ => (rest, ""),
    };
    if user.is_empty() || tty.is_empty() {
        return None;
    }
    Some(Login {
        user: clean(user, MAX_NAME),
        line: clean(tty, MAX_NAME),
        since: clean(since, MAX_NAME),
        from: clean(from, MAX_TEXT),
    })
}

/// Una línea de `ip -o addr show`:
/// «2: eth0    inet 10.0.0.5/24 brd 10.0.0.255 scope global eth0\ …».
fn parse_ip_line(line: &str) -> Option<Address> {
    let fields: Vec<&str> = line.split_whitespace().take(24).collect();
    if fields.len() < 4 || !fields[0].ends_with(':') {
        return None;
    }
    let ipv6 = match fields[2] {
        "inet" => false,
        "inet6" => true,
        _ => return None,
    };
    // Las interfaces de un par (`veth0@if5`) llevan su pareja detrás.
    let interface = fields[1].split('@').next().unwrap_or(fields[1]);
    let scope = fields
        .iter()
        .position(|w| *w == "scope")
        .and_then(|i| fields.get(i + 1))
        .copied()
        .unwrap_or("");
    Some(Address {
        interface: clean(interface, MAX_NAME),
        address: clean(fields[3], MAX_NAME),
        ipv6,
        scope: clean(scope, MAX_NAME),
    })
}

/// Una línea de `ifconfig`. Las que empiezan sin sangría abren una interfaz
/// («en0: flags=…», «eth0 Link encap…»); las sangradas dicen sus
/// direcciones («inet 10.0.0.5 netmask…», «inet addr:10.0.0.5 Bcast:…»).
fn parse_ifconfig(line: &str, interface: &mut String) -> Option<Address> {
    let indented = line.starts_with(char::is_whitespace);
    let mut words = line.split_whitespace();
    let first = words.next()?;
    if !indented {
        *interface = clean(first.trim_end_matches(':'), MAX_NAME);
        return None;
    }
    let ipv6 = match first {
        "inet" => false,
        "inet6" => true,
        _ => return None,
    };
    let mut address = words.next()?;
    if address == "addr:" {
        address = words.next()?;
    }
    let address = address.strip_prefix("addr:").unwrap_or(address);
    if interface.is_empty() || address.is_empty() {
        return None;
    }
    Some(Address {
        interface: interface.clone(),
        address: clean(address, MAX_NAME),
        ipv6,
        scope: String::new(),
    })
}

/// La carga media de la salida de `uptime` («… load average: 0.52, 0.40,
/// 0.31» en Linux y BSD, «… load averages: 1.20 1.10 0.98» en macOS).
pub(super) fn parse_uptime_load(text: &str) -> Option<[f32; 3]> {
    let (_, rest) = text.rsplit_once("load average")?;
    let rest = rest.strip_prefix('s').unwrap_or(rest).trim_start();
    let rest = rest.strip_prefix(':')?;
    let values: Vec<f32> = rest
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .take(3)
        .filter_map(|p| p.parse().ok())
        .filter(|v: &f32| v.is_finite() && *v >= 0.0)
        .collect();
    match values[..] {
        [a, b, c] => Some([a, b, c]),
        _ => None,
    }
}

/// Lo recibido de una muestra, mientras llega.
#[derive(Default)]
struct Block {
    detail: Detail,
    /// Los sistemas de ficheros se analizan como en la barra.
    raw: Raw,
    /// Tiempos (total, inactivo) de cada núcleo.
    cores: Vec<(u64, u64)>,
    /// Interfaz de la que habla `ifconfig` en este momento.
    interface: String,
}

impl Block {
    fn line(&mut self, key: &str, value: &str) {
        let d = &mut self.detail;
        match key {
            "cpumodel" => d.cpu_model = clean(value, MAX_TEXT),
            "kver" => d.kernel_version = clean(value, MAX_TEXT),
            "addr" => {
                if d.addresses.len() < MAX_ADDRESSES
                    && let Some(address) = parse_ip_line(value)
                {
                    d.addresses.push(address);
                }
            }
            "ifc" => {
                if let Some(address) = parse_ifconfig(value, &mut self.interface)
                    && d.addresses.len() < MAX_ADDRESSES
                {
                    d.addresses.push(address);
                }
            }
            "core" => {
                if self.cores.len() < MAX_CORES
                    && let Some(times) = cpu_times(value)
                {
                    self.cores.push(times);
                }
            }
            "uptime" => d.load = parse_uptime_load(value),
            "mount" | "mnt" | "disk" => self.raw.line(key, value),
            "pcpu" => {
                if d.by_cpu.len() < TOP_PROCESSES
                    && let Some(process) = parse_process(value)
                {
                    d.by_cpu.push(process);
                }
            }
            "pmem" => {
                if d.by_memory.len() < TOP_PROCESSES
                    && let Some(process) = parse_process(value)
                {
                    d.by_memory.push(process);
                }
            }
            "ptotal" => d.process_total = value.trim().parse().ok().filter(|n| *n > 0),
            "who" => {
                if d.logins.len() < MAX_LOGINS
                    && let Some(login) = parse_login(value)
                {
                    d.logins.push(login);
                }
            }
            _ => {}
        }
    }
}

/// Convierte las líneas de la consulta de detalle en muestras.
#[derive(Default)]
pub(super) struct DetailCollector {
    current: Option<Block>,
    /// Tiempos de cada núcleo en la muestra anterior.
    previous_cores: Vec<(u64, u64)>,
}

impl DetailCollector {
    fn finish(&mut self, block: Block) -> Detail {
        let mut detail = block.detail;
        detail.core_count = block.cores.len();
        // El uso de cada núcleo sale de comparar con la muestra anterior.
        if !block.cores.is_empty() && self.previous_cores.len() == block.cores.len() {
            detail.cores = block
                .cores
                .iter()
                .zip(&self.previous_cores)
                .map(|(&(total, idle), &(ptotal, pidle))| {
                    let dt = total.saturating_sub(ptotal);
                    if dt == 0 {
                        0.0
                    } else {
                        let busy = dt.saturating_sub(idle.saturating_sub(pidle));
                        (busy as f32 * 100.0 / dt as f32).clamp(0.0, 100.0)
                    }
                })
                .collect();
        }
        self.previous_cores = block.cores;
        let (_, stats) = block.raw.finish(None, Instant::now());
        detail.disks = stats.disks;
        detail
    }
}

impl Feed for DetailCollector {
    type Out = Detail;

    fn feed(&mut self, line: &str) -> Option<Detail> {
        // Sin quitar la sangría: en `ifconfig` cuenta.
        let line = line.trim_end_matches(['\r', '\n']);
        match line {
            "@@begin" => {
                self.current = Some(Block::default());
                None
            }
            "@@end" => {
                let block = self.current.take()?;
                Some(self.finish(block))
            }
            _ => {
                if let (Some(block), Some((key, value))) = (&mut self.current, line.split_once('='))
                {
                    block.line(key, value);
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(collector: &mut DetailCollector, text: &str) -> Vec<Detail> {
        text.lines().filter_map(|l| collector.feed(l)).collect()
    }

    fn body(cmd: &str) -> &str {
        assert!(
            cmd.starts_with("exec sh -c '") && cmd.ends_with('\''),
            "{cmd}"
        );
        &cmd["exec sh -c '".len()..cmd.len() - 1]
    }

    #[test]
    fn commands_are_safe_and_bounded() {
        for kind in [
            DetailKind::System,
            DetailKind::Cpu,
            DetailKind::Disks,
            DetailKind::Processes,
            DetailKind::Users,
        ] {
            let cmd = detail_command(0, kind);
            let body = body(&cmd);
            // Ni comillas simples ni barras invertidas ni saltos de línea.
            assert!(!body.contains(['\'', '\\', '\n']), "{body}");
            assert!(!body.contains("sudo"), "{body}");
            assert!(body.contains(&format!("detalle={}", kind.marker())));
            assert!(body.ends_with("sleep $s; s=1; done"), "{body}");
            // Toda salida de un programa pasa por un tope de líneas.
            for program in ["ps -A -o pid=,user", "who ", "df -Pk", "ip -o", "ifconfig"] {
                if let Some(at) = body.find(program) {
                    let rest = &body[at..];
                    let end = rest.find("; ").unwrap_or(rest.len());
                    assert!(rest[..end].contains("head -n"), "{program}: {body}");
                }
            }
        }
        assert!(detail_command(7, DetailKind::Users).contains("s=7; done"));
        assert!(detail_command(99_999, DetailKind::Users).contains("s=3600; done"));
    }

    #[test]
    fn processes_from_ps_including_hostile_lines() {
        let text = "\
@@begin
pcpu=  4242 www-data  87.5  2.1  43520 php-fpm: pool www
pcpu=     1 root       0.0  0.1  12000 systemd
pcpu=    77 root      350,5  1.0   5000 compilador
pcpu=basura
pcpu=   12 ana        -3    1.0  100 menos
pcpu=   13 ana        nan   1.0  100 nan
pcpu=   14 ana        1e30  1.0  100 enorme
pcpu=   15 ana        1e40  1.0  100 infinito
pmem=  900 postgres   1.0 25.0 4096000 postgres
pmem=  901 ana        0.0 999 1 \x1b[31mrojo\x07
ptotal=345
@@end
";
        let mut c = DetailCollector::default();
        let got = feed(&mut c, text);
        assert_eq!(got.len(), 1);
        let d = &got[0];
        let pids: Vec<u32> = d.by_cpu.iter().map(|p| p.pid).collect();
        assert_eq!(pids, vec![4242, 1, 77, 14]);
        assert_eq!(d.by_cpu[0].user, "www-data");
        assert_eq!(d.by_cpu[0].command, "php-fpm: pool www");
        assert_eq!((d.by_cpu[0].cpu, d.by_cpu[0].rss), (87.5, 43_520));
        assert_eq!(d.by_cpu[2].cpu, 350.5);
        assert_eq!(d.by_cpu[3].cpu, 100_000.0);
        assert_eq!(d.by_memory[0].memory, 25.0);
        // Los porcentajes se acotan y los caracteres de control se quitan.
        assert_eq!(d.by_memory[1].memory, 100.0);
        assert_eq!(d.by_memory[1].command, "[31mrojo");
        assert_eq!(d.process_total, Some(345));
    }

    #[test]
    fn long_lists_and_texts_are_capped() {
        let mut text = String::from("@@begin\n");
        for i in 0..5000 {
            text.push_str(&format!(
                "pcpu={i} u 1.0 1.0 10 orden{}\n",
                "x".repeat(2000)
            ));
            text.push_str(&format!("who=u{i} pts/{i} 2026-11-30 08:10 (h{i})\n"));
            text.push_str(&format!("core=cpu{i} 1 2 3 4 5 6 7 8\n"));
            text.push_str(&format!(
                "addr={i}: eth{i} inet 10.0.{i}.1/24 scope global\n"
            ));
        }
        text.push_str("@@end\n");
        let mut c = DetailCollector::default();
        let d = &feed(&mut c, &text)[0];
        assert_eq!(d.by_cpu.len(), TOP_PROCESSES);
        assert!(
            d.by_cpu
                .iter()
                .all(|p| p.command.chars().count() <= MAX_TEXT)
        );
        assert_eq!(d.logins.len(), MAX_LOGINS);
        assert_eq!(d.core_count, MAX_CORES);
        assert_eq!(d.addresses.len(), MAX_ADDRESSES);
        // Una muestra sin cerrar no produce nada.
        let mut c = DetailCollector::default();
        assert!(feed(&mut c, "@@begin\nwho=ana pts/0 x\n").is_empty());
    }

    #[test]
    fn logins_from_who() {
        let text = "\
@@begin
who=root     pts/0        2026-11-30 08:10 (10.0.0.1)
who=ana      tty7         2026-11-30 08:00 (:0)
who=luis     tty1         2026-11-29 22:15
who=mac      ttys000  Nov 30 08:10
who=solo
who=raro     pts/9        hoy (sin cerrar
@@end
";
        let mut c = DetailCollector::default();
        let d = &feed(&mut c, text)[0];
        let got: Vec<(&str, &str, &str, &str)> = d
            .logins
            .iter()
            .map(|l| {
                (
                    l.user.as_str(),
                    l.line.as_str(),
                    l.since.as_str(),
                    l.from.as_str(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ("root", "pts/0", "2026-11-30 08:10", "10.0.0.1"),
                ("ana", "tty7", "2026-11-30 08:00", ":0"),
                ("luis", "tty1", "2026-11-29 22:15", ""),
                ("mac", "ttys000", "Nov 30 08:10", ""),
                ("raro", "pts/9", "hoy (sin cerrar", ""),
            ]
        );
    }

    #[test]
    fn addresses_from_ip_and_ifconfig() {
        let text = "\
@@begin
kver=#45-Ubuntu SMP PREEMPT_DYNAMIC Fri Aug 30 12:02:04 UTC 2024
cpumodel= Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz
addr=1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever preferred_lft forever
addr=2: eth0    inet 10.0.0.5/24 brd 10.0.0.255 scope global dynamic eth0\\       valid_lft 85000sec
addr=2: eth0    inet6 fe80::1/64 scope link \\       valid_lft forever preferred_lft forever
addr=7: veth12@if6    inet6 fe80::2/64 scope link
addr=3: wlan0    link/ether 00:11:22:33:44:55
addr=basura
@@end
";
        let mut c = DetailCollector::default();
        let d = &feed(&mut c, text)[0];
        assert_eq!(d.cpu_model, "Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz");
        assert!(d.kernel_version.starts_with("#45-Ubuntu"));
        let got: Vec<(&str, &str, bool, &str)> = d
            .addresses
            .iter()
            .map(|a| {
                (
                    a.interface.as_str(),
                    a.address.as_str(),
                    a.ipv6,
                    a.scope.as_str(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ("lo", "127.0.0.1/8", false, "host"),
                ("eth0", "10.0.0.5/24", false, "global"),
                ("eth0", "fe80::1/64", true, "link"),
                ("veth12", "fe80::2/64", true, "link"),
            ]
        );

        // macOS / BSD y el ifconfig antiguo de Linux.
        let text = "\
@@begin
ifc=lo0: flags=8049<UP,LOOPBACK,RUNNING,MULTICAST> mtu 16384
ifc=\tinet 127.0.0.1 netmask 0xff000000
ifc=\tinet6 fe80::1%lo0 prefixlen 64 scopeid 0x1
ifc=en0: flags=8863<UP,BROADCAST,SMART,RUNNING,SIMPLEX,MULTICAST> mtu 1500
ifc=\tether 3c:22:fb:00:00:01
ifc=\tinet 192.168.1.20 netmask 0xffffff00 broadcast 192.168.1.255
ifc=eth1      Link encap:Ethernet  HWaddr 00:11:22:33:44:55
ifc=          inet addr:10.1.2.3  Bcast:10.1.2.255  Mask:255.255.255.0
ifc=          inet6 addr: fe80::211:22ff:fe33:4455/64 Scope:Link
ifc=
@@end
";
        let mut c = DetailCollector::default();
        let d = &feed(&mut c, text)[0];
        let got: Vec<(&str, &str, bool)> = d
            .addresses
            .iter()
            .map(|a| (a.interface.as_str(), a.address.as_str(), a.ipv6))
            .collect();
        assert_eq!(
            got,
            vec![
                ("lo0", "127.0.0.1", false),
                ("lo0", "fe80::1%lo0", true),
                ("en0", "192.168.1.20", false),
                ("eth1", "10.1.2.3", false),
                ("eth1", "fe80::211:22ff:fe33:4455/64", true),
            ]
        );
    }

    #[test]
    fn per_core_usage_needs_two_samples() {
        let first = "@@begin\ncore=cpu0 100 0 100 800 0 0 0 0 0 0\n\
                     core=cpu1 500 0 0 500 0 0 0 0 0 0\n@@end\n";
        let mut c = DetailCollector::default();
        let d = &feed(&mut c, first)[0];
        assert_eq!(d.core_count, 2);
        assert!(d.cores.is_empty());
        // cpu0: 100 tics, 50 inactivos; cpu1: 100 tics, ninguno inactivo.
        let second = "@@begin\ncore=cpu0 125 0 125 850 0 0 0 0 0 0\n\
                      core=cpu1 600 0 0 500 0 0 0 0 0 0\n@@end\n";
        let d = &feed(&mut c, second)[0];
        assert_eq!(d.cores, vec![50.0, 100.0]);
        // Contadores que retroceden o desbordan no dan valores absurdos.
        let third = format!(
            "@@begin\ncore=cpu0 1 0 0 0 0 0 0 0\ncore=cpu1 {m} {m} {m} {m} {m} 0 0 0\n@@end\n",
            m = u64::MAX
        );
        let d = &feed(&mut c, &third)[0];
        assert_eq!(d.cores.len(), 2);
        assert!(d.cores.iter().all(|v| (0.0..=100.0).contains(v)));
    }

    #[test]
    fn load_from_uptime() {
        assert_eq!(
            parse_uptime_load(" 10:00:01 up 3 days,  2 users,  load average: 0.52, 0.40, 0.31"),
            Some([0.52, 0.40, 0.31])
        );
        assert_eq!(
            parse_uptime_load("10:00  up 3 days, 2 users, load averages: 1.20 1.10 0.98"),
            Some([1.2, 1.1, 0.98])
        );
        assert_eq!(parse_uptime_load("load average: 1, 2"), None);
        assert_eq!(parse_uptime_load("nada que ver"), None);
        assert_eq!(parse_uptime_load("load average: -1, nan, 2"), None);
    }

    #[test]
    fn filesystems_with_types_from_proc_or_mount() {
        let text = "\
@@begin
mount=ext4 rw,relatime /
mount=tmpfs rw,nosuid /run
disk=Filesystem 1024-blocks Used Available Capacity Mounted on
disk=/dev/sda1 100 60 40 60% /
disk=tmpfs 100 1 99 1% /run
@@end
";
        let mut c = DetailCollector::default();
        let d = &feed(&mut c, text)[0];
        let got: Vec<(&str, &str)> = d
            .disks
            .iter()
            .map(|d| (d.mount.as_str(), d.kind.as_str()))
            .collect();
        assert_eq!(got, vec![("/", "ext4"), ("/run", "tmpfs")]);

        let text = "\
@@begin
mnt=/dev/disk3s1s1 on / (apfs, sealed, local, read-only, journaled)
mnt=/dev/disk3s5 on /System/Volumes/Data (apfs, local, journaled, nobrowse)
mnt=/dev/ada0p2 on /usr/home (ufs, local, journaled soft-updates)
mnt=/dev/root on /mnt/con espacio type ext4 (rw,relatime)
mnt=basura sin formato
disk=/dev/disk3s1s1 488245288 10000000 250000000 4% /
disk=/dev/disk3s5 488245288 230000000 250000000 48% /System/Volumes/Data
disk=/dev/ada0p2 1000 500 500 50% /usr/home
disk=/dev/root 1000 500 500 50% /mnt/con espacio
@@end
";
        let mut c = DetailCollector::default();
        let d = &feed(&mut c, text)[0];
        let got: Vec<(&str, &str, bool)> = d
            .disks
            .iter()
            .map(|d| (d.mount.as_str(), d.kind.as_str(), d.read_only))
            .collect();
        assert_eq!(
            got,
            vec![
                ("/", "apfs", true),
                ("/System/Volumes/Data", "apfs", false),
                ("/usr/home", "ufs", false),
                ("/mnt/con espacio", "ext4", false),
            ]
        );
    }

    #[test]
    fn addresses_really_come_from_ip_or_ifconfig() {
        // Las dos vías de la orden de sistema, con lo que haya instalado aquí
        // (sin `ip` se usa `ifconfig`).
        let run = |cmd: String| {
            let out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(cmd.replace("while :;", "for once in 1;"))
                .output()
                .unwrap();
            let mut c = DetailCollector::default();
            feed(&mut c, &String::from_utf8_lossy(&out.stdout))
        };
        let has = |program: &str| {
            std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(format!("command -v {program}"))
                .output()
                .is_ok_and(|o| o.status.success())
        };
        let loopback = |d: &Detail| {
            d.addresses
                .iter()
                // (En Linux «lo»; en macOS y los BSD, «lo0».)
                .any(|a| {
                    a.interface.starts_with("lo") && a.address.starts_with("127.0.0.1") && !a.ipv6
                })
        };
        if !std::path::Path::new("/bin/sh").exists() {
            return;
        }
        let command = detail_command(1, DetailKind::System);
        if has("ip") {
            let got = run(command.clone());
            assert!(loopback(&got[0]), "{got:?}");
        }
        if has("ifconfig") {
            let got = run(command.replace("command -v ip ", "command -v ip-que-no-hay "));
            assert!(loopback(&got[0]), "{got:?}");
        }
    }

    #[test]
    fn the_commands_really_run_in_a_posix_shell() {
        // Las mismas órdenes que se mandan al servidor, ejecutadas aquí.
        if !std::path::Path::new("/bin/sh").exists() {
            return;
        }
        for kind in [
            DetailKind::System,
            DetailKind::Cpu,
            DetailKind::Disks,
            DetailKind::Processes,
            DetailKind::Users,
        ] {
            let cmd = detail_command(1, kind).replace("while :;", "for once in 1;");
            let out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(&cmd)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{kind:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let text = String::from_utf8_lossy(&out.stdout);
            let mut c = DetailCollector::default();
            let got = feed(&mut c, &text);
            assert_eq!(got.len(), 1, "{kind:?}: {text}");
            let d = &got[0];
            if !std::path::Path::new("/proc/stat").exists() {
                continue;
            }
            match kind {
                DetailKind::System => assert!(!d.kernel_version.is_empty(), "{text}"),
                DetailKind::Cpu => assert!(d.core_count >= 1, "{text}"),
                DetailKind::Disks => {
                    assert!(d.disks.iter().any(|d| d.mount == "/"), "{text}");
                    assert!(d.disks.iter().any(|d| !d.kind.is_empty()), "{text}");
                }
                DetailKind::Processes => {
                    // Si hay `ps` (en un contenedor mínimo puede faltar).
                    if std::path::Path::new("/bin/ps").exists() {
                        assert!(!d.by_cpu.is_empty() && !d.by_memory.is_empty(), "{text}");
                        assert!(d.by_memory.windows(2).all(|w| w[0].rss >= w[1].rss));
                    }
                }
                DetailKind::Users => {}
            }
        }
    }
}
