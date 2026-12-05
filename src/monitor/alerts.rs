//! Lo que pasa de los umbrales de la barra (aviso, naranja; error, rojo),
//! para resumirlo al final de ella: «⚠ /home:95% /:80% +2».
//!
//! Entra lo que la barra enseña con su color (la CPU, la memoria, el
//! intercambio, la carga y los discos de la lista, si se muestran) y, si se
//! pide, los demás discos montados que haya encontrado el repaso de todos
//! ([`Stats::mounted`]). La CPU, que sube y baja de una muestra a otra,
//! solo avisa si lleva un rato por encima.

use std::collections::VecDeque;

use super::{BarItem, Disk, Point, ServerBar, Stats};
use crate::i18n::{decimal, tr};
use crate::trf;

/// Qué dato pasa del umbral.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlertKind {
    Disk,
    Cpu,
    Load,
    Memory,
    Swap,
}

impl AlertKind {
    /// El dato de la barra que le corresponde (abre el mismo panel).
    pub fn item(self) -> BarItem {
        match self {
            AlertKind::Disk => BarItem::Disk,
            AlertKind::Cpu => BarItem::Cpu,
            AlertKind::Load => BarItem::Load,
            AlertKind::Memory => BarItem::Memory,
            AlertKind::Swap => BarItem::Swap,
        }
    }
}

/// Un dato por encima del umbral de aviso.
#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub kind: AlertKind,
    /// Lo que se enseña delante del valor: el punto de montaje de un disco,
    /// «CPU», «Mem»…
    pub label: String,
    /// El valor: «95%» o, en la carga, la media del último minuto.
    pub value: String,
    /// Lo que se compara con los umbrales (en la carga, por núcleo: puede
    /// pasar de 100).
    pub percent: f32,
    /// Pasa del umbral de error (si no, solo del de aviso).
    pub critical: bool,
    /// Un disco que no está en la lista de rutas de la barra.
    pub unlisted: bool,
}

impl Alert {
    /// Lo que se enseña en la barra: «/home:95%».
    pub fn text(&self) -> String {
        format!("{}:{}", self.label, self.value)
    }

    /// Como [`Alert::text`], con el nombre recortado a `max` caracteres si
    /// es más largo: de un punto de montaje se deja el final
    /// («…/lib/mysql:95%»), que es lo que lo distingue.
    pub fn short_text(&self, max: usize) -> String {
        let count = self.label.chars().count();
        if count <= max.max(2) {
            return self.text();
        }
        let tail: String = self.label.chars().skip(count + 1 - max.max(2)).collect();
        // Mejor desde una barra, si queda algo detrás.
        let tail = match tail.find('/') {
            Some(at) if at + 1 < tail.len() => &tail[at..],
            _ => tail.as_str(),
        };
        format!("…{tail}:{}", self.value)
    }

    /// Identifica el dato entre una muestra y otra (no cambia con el valor).
    pub fn key(&self) -> String {
        match self.kind {
            AlertKind::Disk => format!("disco:{}", self.label),
            kind => format!("{kind:?}"),
        }
    }

    /// Una línea que lo explica (para la descripción emergente).
    pub fn describe(&self) -> String {
        match self.kind {
            AlertKind::Disk if self.unlisted => trf!(
                "Disco {ruta}: {uso} usado (no está en la lista de rutas de la barra)",
                ruta = self.label,
                uso = self.value
            ),
            AlertKind::Disk => trf!(
                "Disco {ruta}: {uso} usado",
                ruta = self.label,
                uso = self.value
            ),
            AlertKind::Cpu => trf!("CPU: {uso} (lleva un rato así)", uso = self.value),
            AlertKind::Load => trf!(
                "Carga: {carga} ({uso} por núcleo)",
                carga = self.value,
                uso = format!("{:.0}%", self.percent)
            ),
            AlertKind::Memory => trf!("Memoria: {uso} en uso", uso = self.value),
            AlertKind::Swap => trf!("Intercambio (swap): {uso} en uso", uso = self.value),
        }
    }
}

/// Muestras seguidas que la CPU tiene que pasar del umbral para avisar:
/// las que caben en unos quince segundos, entre una y tres.
pub fn cpu_samples(interval: u32) -> usize {
    let interval = interval.clamp(1, 3600);
    (15u32.div_ceil(interval)).clamp(1, 3) as usize
}

fn percent_text(percent: f32) -> String {
    format!("{:.0}%", percent.clamp(0.0, 999.0))
}

/// Lo que pasa de los umbrales en esta muestra, ordenado: primero lo que
/// pasa del de error y, dentro de cada grupo, de mayor a menor.
/// `history` son las últimas muestras (la última, la de `stats`).
pub fn alerts(stats: &Stats, history: &VecDeque<Point>, config: &ServerBar) -> Vec<Alert> {
    let mut out = vec![];
    let shows = |item: BarItem| config.items.contains(&item);
    // La CPU, si lleva unas cuantas muestras seguidas por encima (el nivel,
    // el más bajo de ellas).
    if shows(BarItem::Cpu)
        && let Some(cpu) = stats.cpu
    {
        let needed = cpu_samples(config.interval);
        let recent: Vec<Option<f32>> = history.iter().rev().take(needed).map(|p| p.cpu).collect();
        if recent.len() == needed && recent.iter().all(Option::is_some) {
            let lowest = recent.iter().flatten().fold(f32::MAX, |a, b| a.min(*b));
            if lowest >= config.warn {
                out.push(Alert {
                    kind: AlertKind::Cpu,
                    label: "CPU".into(),
                    value: percent_text(cpu),
                    percent: cpu,
                    critical: lowest >= config.critical,
                    unlisted: false,
                });
            }
        }
    }
    let mut add = |kind: AlertKind, label: String, value: String, percent: f32, unlisted: bool| {
        if percent.is_finite() && percent >= config.warn {
            out.push(Alert {
                kind,
                label,
                value,
                percent,
                critical: percent >= config.critical,
                unlisted,
            });
        }
    };

    if shows(BarItem::Memory)
        && let Some((used, total)) = stats.memory
    {
        let percent = used as f32 * 100.0 / total.max(1) as f32;
        add(
            AlertKind::Memory,
            "Mem".into(),
            percent_text(percent),
            percent,
            false,
        );
    }
    if shows(BarItem::Swap)
        && let Some((used, total)) = stats.swap
    {
        let percent = used as f32 * 100.0 / total.max(1) as f32;
        add(
            AlertKind::Swap,
            "Swap".into(),
            percent_text(percent),
            percent,
            false,
        );
    }
    if shows(BarItem::Load)
        && let (Some(load), Some(cores)) = (stats.load, stats.cores.filter(|c| *c > 0))
    {
        let percent = load[0] * 100.0 / cores as f32;
        add(
            AlertKind::Load,
            tr("Carga").to_string(),
            decimal(f64::from(load[0]), 2),
            percent,
            false,
        );
    }
    for (disk, unlisted) in disks(stats, config) {
        add(
            AlertKind::Disk,
            disk.mount.clone(),
            percent_text(disk.used_percent()),
            disk.used_percent(),
            unlisted,
        );
    }
    out.sort_by(|a, b| {
        b.critical
            .cmp(&a.critical)
            .then(b.percent.total_cmp(&a.percent))
            .then_with(|| a.label.cmp(&b.label))
    });
    out
}

/// Los discos que se vigilan, sin repetir: los de la lista (si la barra los
/// enseña) y los demás del repaso (si se pide), de la raíz hacia dentro. Un
/// mismo dispositivo montado en dos sitios (montajes enlazados, subvolúmenes)
/// cuenta una vez. Con cada uno, si está fuera de la lista.
fn disks<'a>(stats: &'a Stats, config: &ServerBar) -> Vec<(&'a Disk, bool)> {
    let mut candidates: Vec<(&Disk, bool)> = vec![];
    if config.items.contains(&BarItem::Disk) {
        candidates.extend(stats.disks.iter().map(|d| (d, false)));
    }
    if config.scans_mounts() {
        let mut others: Vec<&Disk> = stats.mounted.iter().collect();
        others.sort_by(|a, b| {
            a.mount
                .len()
                .cmp(&b.mount.len())
                .then(a.mount.cmp(&b.mount))
        });
        candidates.extend(others.into_iter().map(|d| (d, true)));
    }
    let mut seen_mounts: Vec<&str> = vec![];
    let mut seen_devices: Vec<&str> = vec![];
    let mut out = vec![];
    for (disk, unlisted) in candidates {
        // (Solo los que son de verdad un dispositivo: «tmpfs» o «none» se
        // llaman igual siendo cosas distintas.)
        let device = disk
            .filesystem
            .starts_with('/')
            .then_some(disk.filesystem.as_str());
        if seen_mounts.contains(&disk.mount.as_str())
            || device.is_some_and(|d| seen_devices.contains(&d))
        {
            continue;
        }
        seen_mounts.push(&disk.mount);
        if let Some(device) = device {
            seen_devices.push(device);
        }
        out.push((disk, unlisted));
    }
    out
}

/// Cuántos avisos se enseñan: como mucho `max` y los que quepan en `room`
/// de ancho, donde `widths` es lo que ocupa cada uno (con su separación) y
/// `more`, lo que ocupa el «+N» de los que no se enseñan. Siempre al menos
/// uno, si hay alguno.
pub fn fitting(widths: &[f32], room: f32, more: f32, max: usize) -> usize {
    let head = widths.len().min(max);
    if head == 0 {
        return 0;
    }
    let total: f32 = widths[..head].iter().sum();
    if head == widths.len() && total <= room {
        return head;
    }
    // Queda alguno fuera: el «+N» que los cuenta ocupa su sitio.
    let mut used = more;
    let mut shown = 0;
    for width in &widths[..head] {
        if used + width > room {
            break;
        }
        used += width;
        shown += 1;
    }
    shown.clamp(1, head)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn disk(mount: &str, device: &str, percent: u64) -> Disk {
        Disk {
            mount: mount.into(),
            filesystem: device.into(),
            total: 1000,
            used: percent * 10,
            available: 1000 - percent * 10,
            kind: "ext4".into(),
            read_only: false,
        }
    }

    fn history(cpu: &[f32]) -> VecDeque<Point> {
        let at = Instant::now();
        cpu.iter()
            .map(|c| Point {
                at,
                cpu: Some(*c),
                load: None,
                memory: None,
                swap: None,
                network: None,
            })
            .collect()
    }

    fn texts(list: &[Alert]) -> Vec<String> {
        list.iter().map(Alert::text).collect()
    }

    #[test]
    fn worst_first_then_from_higher_to_lower() {
        let config = ServerBar::default(); // aviso 75 %, error 90 %
        let stats = Stats {
            disks: vec![disk("/", "/dev/sda1", 80), disk("/boot", "/dev/sda2", 20)],
            mounted: vec![
                disk("/var", "/dev/sdc1", 76),
                disk("/home", "/dev/sdb1", 95),
                disk("/srv", "/dev/sdd1", 92),
            ],
            memory: Some((85, 100)),
            ..Default::default()
        };
        let list = alerts(&stats, &VecDeque::new(), &config);
        assert_eq!(
            texts(&list),
            ["/home:95%", "/srv:92%", "Mem:85%", "/:80%", "/var:76%"]
        );
        assert_eq!(
            list.iter().map(|a| a.critical).collect::<Vec<_>>(),
            [true, true, false, false, false]
        );
        assert_eq!(
            list.iter().map(|a| a.unlisted).collect::<Vec<_>>(),
            [true, true, false, false, true]
        );
        assert_eq!(list[0].key(), "disco:/home");
        assert!(
            list[0].describe().contains("no está en la lista"),
            "{list:?}"
        );
        assert!(!list[3].describe().contains("no está en la lista"));

        // Los nombres largos se recortan por delante (en la descripción
        // emergente van enteros).
        let long = Alert {
            label: "/var/lib/docker/volumes/datos/_data".into(),
            ..list[0].clone()
        };
        assert_eq!(long.short_text(24), "…/volumes/datos/_data:95%");
        assert_eq!(list[0].short_text(24), "/home:95%");
        let no_slash = Alert {
            label: "abcdefghijklmnopqrstuvwxyz".into(),
            ..list[0].clone()
        };
        assert_eq!(no_slash.short_text(10), "…rstuvwxyz:95%");
        assert!(
            long.describe()
                .contains("/var/lib/docker/volumes/datos/_data")
        );

        // Sin nada que pase del umbral, nada.
        let calm = Stats {
            disks: vec![disk("/", "/dev/sda1", 10)],
            memory: Some((10, 100)),
            ..Default::default()
        };
        assert!(alerts(&calm, &VecDeque::new(), &config).is_empty());
    }

    #[test]
    fn the_same_disk_is_not_repeated() {
        let config = ServerBar::default();
        let stats = Stats {
            disks: vec![disk("/", "/dev/vda", 91)],
            mounted: vec![
                // El repaso trae también el de la lista, y montajes enlazados
                // del mismo dispositivo (como los de un contenedor).
                disk("/", "/dev/vda", 91),
                disk("/etc/hosts", "/dev/vda", 91),
                disk("/var/lib/docker", "/dev/vda", 91),
                // Dos cosas distintas que se llaman igual sí cuentan.
                disk("/a", "pool", 80),
                disk("/b", "pool", 80),
            ],
            ..Default::default()
        };
        let list = alerts(&stats, &VecDeque::new(), &config);
        assert_eq!(texts(&list), ["/:91%", "/a:80%", "/b:80%"]);
        assert!(!list[0].unlisted);
    }

    #[test]
    fn what_is_hidden_or_switched_off_does_not_warn() {
        let mut config = ServerBar::default();
        let stats = Stats {
            disks: vec![disk("/", "/dev/sda1", 95)],
            mounted: vec![disk("/home", "/dev/sdb1", 95)],
            swap: Some((99, 100)),
            load: Some([7.9, 1.0, 1.0]),
            cores: Some(4),
            ..Default::default()
        };
        // Por defecto no se muestran ni el intercambio ni la carga.
        assert_eq!(
            texts(&alerts(&stats, &VecDeque::new(), &config)),
            ["/:95%", "/home:95%"]
        );
        config.items.extend([BarItem::Swap, BarItem::Load]);
        assert_eq!(
            texts(&alerts(&stats, &VecDeque::new(), &config)),
            ["Carga:7,90", "Swap:99%", "/:95%", "/home:95%"]
        );
        // Sin avisar de los demás discos.
        config.other_disks = false;
        assert!(!config.scans_mounts());
        assert_eq!(alerts(&stats, &VecDeque::new(), &config).len(), 3);
        // Sin el disco en la barra, el de la lista no entra; los del repaso
        // (con la raíz incluida), sí.
        config.other_disks = true;
        config.items.retain(|i| *i != BarItem::Disk);
        let stats = Stats {
            mounted: vec![disk("/", "/dev/sda1", 95)],
            ..stats
        };
        let list = alerts(&stats, &VecDeque::new(), &config);
        assert!(
            list.iter().any(|a| a.text() == "/:95%" && a.unlisted),
            "{list:?}"
        );
        // Sin el resumen, no se repasan los demás discos.
        config.alerts = false;
        assert!(!config.scans_mounts());
    }

    #[test]
    fn the_cpu_warns_only_if_it_stays_high() {
        let config = ServerBar::default(); // cada 5 s: tres muestras
        assert_eq!(cpu_samples(5), 3);
        assert_eq!(cpu_samples(1), 3);
        assert_eq!(cpu_samples(8), 2);
        assert_eq!(cpu_samples(30), 1);
        let stats = |cpu: f32| Stats {
            cpu: Some(cpu),
            ..Default::default()
        };
        // Un pico suelto no avisa.
        assert!(alerts(&stats(99.0), &history(&[10.0, 20.0, 99.0]), &config).is_empty());
        // Tampoco con pocas muestras aún.
        assert!(alerts(&stats(99.0), &history(&[99.0, 99.0]), &config).is_empty());
        // Tres seguidas: avisa, con el valor de ahora y el nivel de la más
        // baja.
        let list = alerts(&stats(99.0), &history(&[5.0, 80.0, 95.0, 99.0]), &config);
        assert_eq!(texts(&list), ["CPU:99%"]);
        assert!(!list[0].critical);
        let list = alerts(&stats(97.0), &history(&[92.0, 95.0, 97.0]), &config);
        assert!(list[0].critical);
    }

    #[test]
    fn what_does_not_fit_is_counted() {
        // Todo cabe (y el tope lo permite).
        assert_eq!(fitting(&[50.0, 60.0, 40.0], 150.0, 20.0, 3), 3);
        // No cabe: los que quepan dejando sitio al «+N».
        assert_eq!(fitting(&[50.0, 60.0, 40.0], 149.0, 20.0, 3), 2);
        assert_eq!(fitting(&[50.0, 60.0, 40.0], 120.0, 20.0, 3), 1);
        // Siempre al menos uno.
        assert_eq!(fitting(&[300.0, 60.0], 100.0, 20.0, 3), 1);
        assert_eq!(fitting(&[], 100.0, 20.0, 3), 0);
        // Con tope: aunque quepan más, no se enseñan; y el «+N» de los que
        // sobran ocupa sitio aunque todos cupieran.
        assert_eq!(fitting(&[50.0, 60.0, 40.0], 150.0, 20.0, 2), 2);
        assert_eq!(fitting(&[50.0, 60.0, 40.0], 130.0, 20.0, 2), 2);
        assert_eq!(fitting(&[50.0, 60.0, 40.0], 120.0, 20.0, 2), 1);
        assert_eq!(fitting(&[50.0], 60.0, 20.0, 2), 1);
        assert_eq!(fitting(&[], 100.0, 20.0, 2), 0);
    }
}
