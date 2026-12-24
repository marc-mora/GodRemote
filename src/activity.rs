//! Registro del panel de actividad: una sola lista con lo que GodRemote
//! está haciendo ahora mismo.
//!
//! GodRemote tiene cosas en marcha en muchos sitios a la vez
//! (transferencias del explorador, túneles del gestor, ficheros seguidos y
//! vigilados, copias programadas, el panel de estado, navegadores
//! tunelizados, una orden en varios equipos) y cada una vive en su ventana.
//! Aquí **no** se planifica nada ni se guarda otra copia de su estado: cada
//! módulo sigue siendo el dueño de lo suyo y, en cada fotograma, dice lo que
//! tiene en marcha con un [`Item`]. El registro solo los junta, les pone
//! desde cuándo están y **recuerda lo que ya terminó** el tiempo justo para
//! que se vea (eso es lo único que los módulos no guardan).
//!
//! Nada de esto se escribe en disco: es lo que pasa en esta sesión y al
//! cerrar la aplicación no queda nada en marcha.
//!
//! La lista la pinta [`crate::ui::activity_view`], que es también quien
//! recorre las fuentes.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::{mark, trf};

/// Lo que terminó bien se queda esto en la lista y después se va solo. Lo
/// que falló se queda hasta que el usuario lo quite.
pub const KEEP_DONE: Duration = Duration::from_secs(60);

/// Filas que se guardan como mucho; si llegan más, se van las terminadas
/// más antiguas (lo que está en marcha nunca se tira).
pub const MAX_ROWS: usize = 200;

/// Caracteres que se enseñan de un texto (rutas y nombres vienen del
/// servidor).
pub const MAX_TEXT: usize = 120;

/// De dónde sale una fila. También la identifica de un fotograma al
/// siguiente: mientras la fuente la siga dando con el mismo `Source`, es la
/// misma fila.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// Transferencias del explorador, por pestaña y lote: las que se
    /// lanzaron de una vez van en una sola fila (véase
    /// [`crate::ui::sftp_view`]).
    Transfer { tab: u64, batch: u64 },
    /// Lo que se ha soltado sobre la pestaña de un terminal y se está
    /// subiendo a su equipo.
    Dropped { tab: u64 },
    /// Un túnel del gestor.
    Tunnel(Uuid),
    /// Un navegador tunelizado abierto, por el equipo que lo tunela.
    Browser(Uuid),
    /// Un fichero que se está siguiendo, por su pestaña.
    Follow { tab: u64 },
    /// La mirada de un fichero vigilado.
    Watch(Uuid),
    /// Una pasada de una copia programada de carpetas.
    Copy(Uuid),
    /// El panel de estado con sus comprobaciones programadas.
    Checks,
    /// Una orden en los equipos de una carpeta.
    Fleet,
    /// Una tanda de «Conectar con todos», por su número: así, la que falló
    /// sigue en la lista aunque se empiece otra.
    ConnectAll(u64),
    /// La difusión del terminal (se escribe en varios a la vez).
    Broadcast,
    /// La descarga de una versión nueva de GodRemote.
    Update,
}

impl Source {
    /// Emoji de la fila. Las transferencias ponen el suyo (sube, baja,
    /// sincroniza), que depende de la dirección.
    pub fn icon(self) -> &'static str {
        match self {
            Source::Transfer { .. } | Source::Dropped { .. } => "⬆",
            Source::Tunnel(_) => "🔀",
            Source::Browser(_) => "🌐",
            Source::Follow { .. } => "📜",
            Source::Watch(_) => "👁",
            Source::Copy(_) => "🕘",
            Source::Checks => "📊",
            Source::Fleet => "⚡",
            Source::ConnectAll(_) => "🔌",
            Source::Broadcast => "📡",
            Source::Update => "⬇",
        }
    }

    /// Qué clase de cosa es, para la columna de la izquierda (sin traducir:
    /// `tr` al pintarla).
    pub fn kind(self) -> &'static str {
        match self {
            Source::Transfer { .. } => mark!("Transferencia"),
            Source::Dropped { .. } => mark!("Subida"),
            Source::Tunnel(_) => mark!("Túnel"),
            Source::Browser(_) => mark!("Navegador"),
            Source::Follow { .. } => mark!("Fichero seguido"),
            Source::Watch(_) => mark!("Fichero vigilado"),
            Source::Copy(_) => mark!("Copia programada"),
            Source::Checks => mark!("Panel de estado"),
            Source::Fleet => mark!("Orden en varios equipos"),
            Source::ConnectAll(_) => mark!("Conectar con todos"),
            Source::Broadcast => mark!("Difusión"),
            Source::Update => mark!("Versión nueva"),
        }
    }
}

/// Cómo va algo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum How {
    /// En marcha ahora mismo.
    Running,
    /// Terminó, y sin problemas.
    Done,
    /// Terminó mal, con el motivo (ya saneado: véase [`shown`]).
    Failed(String),
}

impl How {
    pub fn is_running(&self) -> bool {
        *self == How::Running
    }
}

/// Un texto listo para la lista: una sola línea, sin caracteres de control
/// ni invisibles y recortado. Las rutas, los nombres y los errores vienen
/// del servidor, así que ninguno se enseña tal cual.
pub fn shown(text: &str) -> String {
    crate::containers::shown(text, MAX_TEXT)
}

/// Lo hecho y lo que falta: bytes de una transferencia, o cosas contadas
/// (ficheros, equipos).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Bytes { done: u64, total: u64 },
    Steps { done: u64, total: u64 },
}

impl Progress {
    /// Lo hecho, de 0 a 1; `None` mientras no se sepa cuánto hay que hacer.
    pub fn fraction(self) -> Option<f32> {
        let (done, total) = match self {
            Progress::Bytes { done, total } | Progress::Steps { done, total } => (done, total),
        };
        (total > 0).then(|| (done as f32 / total as f32).clamp(0.0, 1.0))
    }
}

/// Lo que una fuente dice de algo suyo en este fotograma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub source: Source,
    /// Emoji de la fila (el de la fuente, salvo que se cambie).
    pub icon: &'static str,
    /// Qué es: el nombre del túnel, el fichero, «12 ficheros»… Ya
    /// traducido y saneado.
    pub what: String,
    /// De qué equipo; vacío si es cosa de este.
    pub host: String,
    pub how: How,
    /// Lo que lleva hecho, cuando se sabe.
    pub progress: Option<Progress>,
    /// Cuántas cosas agrupa la fila (1 si es una sola).
    pub count: usize,
    /// En qué va ahora: el fichero en curso, «Conectando…». Si ya ha
    /// terminado, cómo (vacío: «Ha terminado»).
    pub detail: String,
    /// Se puede parar de verdad (si no, la fila no ofrece pararlo).
    pub can_stop: bool,
}

impl Item {
    /// Una fila en marcha, sin nada más.
    pub fn new(source: Source, what: impl AsRef<str>) -> Self {
        Self {
            source,
            icon: source.icon(),
            what: shown(what.as_ref()),
            host: String::new(),
            how: How::Running,
            progress: None,
            count: 1,
            detail: String::new(),
            can_stop: false,
        }
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = icon;
        self
    }

    pub fn host(mut self, host: impl AsRef<str>) -> Self {
        self.host = shown(host.as_ref());
        self
    }

    pub fn detail(mut self, detail: impl AsRef<str>) -> Self {
        self.detail = shown(detail.as_ref());
        self
    }

    /// Bytes hechos y bytes en total (una transferencia).
    pub fn bytes(mut self, done: u64, total: u64) -> Self {
        self.progress = Some(Progress::Bytes { done, total });
        self
    }

    /// Cosas hechas y cosas en total (equipos de una orden, ficheros).
    pub fn steps(mut self, done: u64, total: u64) -> Self {
        self.progress = Some(Progress::Steps { done, total });
        self
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = count;
        self
    }

    /// Se puede parar: la fila ofrece «⏹ Parar».
    pub fn stoppable(mut self) -> Self {
        self.can_stop = true;
        self
    }

    pub fn done(mut self) -> Self {
        self.how = How::Done;
        self.can_stop = false;
        self
    }

    pub fn failed(mut self, why: impl AsRef<str>) -> Self {
        self.how = How::Failed(shown(why.as_ref()));
        self.can_stop = false;
        self
    }

    /// Terminó: bien, o mal con su motivo.
    pub fn finished(self, error: Option<&str>) -> Self {
        match error {
            Some(why) => self.failed(why),
            None => self.done(),
        }
    }
}

/// Una fila del panel: lo que dijo su fuente y desde cuándo está.
#[derive(Debug, Clone)]
pub struct Entry {
    pub item: Item,
    /// Cuándo apareció en la lista.
    pub since: Instant,
    /// Cuándo dejó de estar en marcha (`None` si sigue).
    pub ended: Option<Instant>,
}

impl Entry {
    /// Lo que lleva en marcha o, si ya terminó, lo que duró.
    pub fn elapsed(&self, now: Instant) -> Duration {
        self.ended
            .unwrap_or(now)
            .saturating_duration_since(self.since)
    }

    /// Lo hecho, de 0 a 1, cuando se sabe cuánto hay que hacer.
    pub fn fraction(&self) -> Option<f32> {
        self.item.progress.and_then(Progress::fraction)
    }

    /// Orden del grupo en la lista: primero lo que corre, luego lo que
    /// falló y por último lo que acabó bien.
    fn phase(&self) -> u8 {
        match self.item.how {
            How::Running => 0,
            How::Failed(_) => 1,
            How::Done => 2,
        }
    }
}

/// Lo que lleva en marcha algo, para enseñarlo: «12 s», «4 min»,
/// «2 h 5 min».
pub fn elapsed_label(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    match secs {
        0..=59 => trf!("{n} s", n = secs),
        60..=3599 => trf!("{n} min", n = secs / 60),
        _ => trf!("{h} h {m} min", h = secs / 3600, m = (secs % 3600) / 60),
    }
}

/// Lo que está pasando ahora mismo, junto. Se rellena en cada fotograma con
/// [`Registry::update`].
#[derive(Debug, Default)]
pub struct Registry {
    entries: BTreeMap<Source, Entry>,
    /// Lo terminado que el usuario ya ha quitado de la lista: no vuelve
    /// mientras su fuente siga dándolo por terminado (un túnel fallido
    /// sigue ahí, en rojo, en su gestor).
    dismissed: BTreeSet<Source>,
}

impl Registry {
    /// Anota lo que hay ahora mismo. `live` es todo lo que las fuentes
    /// tienen que decir en este fotograma: lo que no esté y estuviera en
    /// marcha se da por terminado.
    pub fn update(&mut self, live: Vec<Item>, now: Instant) {
        let mut seen = BTreeSet::new();
        for item in live {
            let source = item.source;
            if !seen.insert(source) {
                // Dos filas con el mismo origen: se queda la primera (un
                // fallo de quien recorre las fuentes, no del usuario).
                continue;
            }
            if item.how.is_running() {
                self.dismissed.remove(&source);
            } else if self.dismissed.contains(&source) {
                continue;
            }
            match self.entries.get_mut(&source) {
                Some(entry) => {
                    if item.how.is_running() && entry.ended.is_some() {
                        // Había terminado y vuelve a empezar: es otra vez, y
                        // el tiempo se cuenta desde ahora.
                        entry.since = now;
                    }
                    entry.ended = match (&item.how, entry.ended) {
                        (How::Running, _) => None,
                        // La hora de terminar es la primera que se supo.
                        (_, Some(at)) => Some(at),
                        (_, None) => Some(now),
                    };
                    entry.item = item;
                }
                None => {
                    let ended = (!item.how.is_running()).then_some(now);
                    self.entries.insert(
                        source,
                        Entry {
                            item,
                            since: now,
                            ended,
                        },
                    );
                }
            }
        }
        // Lo que su fuente ya no cuenta y estaba en marcha, ha terminado
        // (se cerró su pestaña, se soltó su tarea…).
        for (source, entry) in &mut self.entries {
            if seen.contains(source) || entry.ended.is_some() {
                continue;
            }
            entry.ended = Some(now);
            entry.item.how = How::Done;
            entry.item.can_stop = false;
            entry.item.detail.clear();
        }
        // Un origen del que ya no se sabe nada se puede volver a enseñar.
        self.dismissed.retain(|source| seen.contains(source));
        self.forget_old(now);
    }

    /// Quita lo que ya ha cumplido su tiempo y, si aún hay demasiado, lo
    /// terminado más antiguo. Lo que se quita se da por visto, para que no
    /// vuelva a la lista mientras su fuente lo siga dando por terminado.
    fn forget_old(&mut self, now: Instant) {
        let mut old: Vec<Source> = self
            .entries
            .iter()
            .filter(|(_, entry)| match (&entry.item.how, entry.ended) {
                // Un fallo se queda hasta que se vea.
                (How::Failed(_), _) => false,
                (_, Some(at)) => now.saturating_duration_since(at) >= KEEP_DONE,
                (_, None) => false,
            })
            .map(|(source, _)| *source)
            .collect();
        if self.entries.len() - old.len() > MAX_ROWS {
            // Y si aún sobran, las terminadas más antiguas (incluidos los
            // fallos: nunca se tira lo que está en marcha).
            let mut finished: Vec<(Instant, Source)> = self
                .entries
                .iter()
                .filter(|(source, _)| !old.contains(source))
                .filter_map(|(source, entry)| entry.ended.map(|at| (at, *source)))
                .collect();
            finished.sort();
            let extra = self.entries.len() - old.len() - MAX_ROWS;
            old.extend(finished.into_iter().take(extra).map(|(_, source)| source));
        }
        for source in old {
            self.entries.remove(&source);
            self.dismissed.insert(source);
        }
    }

    /// Las filas en el orden en que se enseñan: lo que corre, lo que falló
    /// y lo que acabó; dentro de cada grupo, lo más reciente arriba.
    pub fn rows(&self) -> Vec<&Entry> {
        let mut rows: Vec<&Entry> = self.entries.values().collect();
        rows.sort_by(|a, b| {
            a.phase()
                .cmp(&b.phase())
                .then(b.since.cmp(&a.since))
                .then(a.item.source.cmp(&b.item.source))
        });
        rows
    }

    /// Cuántas cosas están en marcha.
    pub fn running(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.item.how.is_running())
            .count()
    }

    /// Cuántas han fallado y siguen en la lista.
    pub fn failed(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| matches!(entry.item.how, How::Failed(_)))
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// `true` si hay alguna fila terminada (lo que quita «🧹 Limpiar»).
    pub fn has_finished(&self) -> bool {
        self.entries
            .values()
            .any(|entry| !entry.item.how.is_running())
    }

    /// Quita una fila terminada. Lo que está en marcha no se quita: para
    /// eso está pararlo.
    pub fn forget(&mut self, source: Source) {
        if self
            .entries
            .get(&source)
            .is_some_and(|entry| entry.item.how.is_running())
        {
            return;
        }
        self.entries.remove(&source);
        self.dismissed.insert(source);
    }

    /// Su fuente la retira, esté como esté: ni ha terminado ni ha fallado
    /// nada que haya que enseñar.
    pub fn withdraw(&mut self, source: Source) {
        self.entries.remove(&source);
    }

    /// Quita todo lo terminado (lo que acabó bien y lo que falló).
    pub fn clear_finished(&mut self) {
        let finished: Vec<Source> = self
            .entries
            .iter()
            .filter(|(_, entry)| !entry.item.how.is_running())
            .map(|(source, _)| *source)
            .collect();
        for source in finished {
            self.entries.remove(&source);
            self.dismissed.insert(source);
        }
    }

    /// Dentro de cuánto hay que volver a pintar para que lo terminado
    /// desaparezca a su hora (`None` si no hay nada esperando).
    pub fn next_repaint(&self, now: Instant) -> Option<Duration> {
        self.entries
            .values()
            .filter(|entry| !matches!(entry.item.how, How::Failed(_)))
            .filter_map(|entry| entry.ended)
            .map(|at| KEEP_DONE.saturating_sub(now.saturating_duration_since(at)))
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tunnel(n: u128) -> Source {
        Source::Tunnel(Uuid::from_u128(n))
    }

    fn sources(registry: &Registry) -> Vec<Source> {
        registry
            .rows()
            .iter()
            .map(|entry| entry.item.source)
            .collect()
    }

    #[test]
    fn items_are_registered_updated_and_dropped() {
        let mut registry = Registry::default();
        let now = Instant::now();
        assert!(registry.is_empty());
        assert_eq!(registry.running(), 0);

        // Alta.
        let item = Item::new(tunnel(1), "Proxmox").host("madrid").stoppable();
        registry.update(vec![item], now);
        assert_eq!(registry.running(), 1);
        let row = registry.rows()[0];
        assert_eq!(row.item.what, "Proxmox");
        assert_eq!(row.item.host, "madrid");
        assert!(row.item.can_stop && row.ended.is_none());

        // Actualización: la fila es la misma y conserva desde cuándo está.
        let later = now + Duration::from_secs(30);
        registry.update(
            vec![Item::new(tunnel(1), "Proxmox").detail("Conectando…")],
            later,
        );
        assert_eq!(registry.rows().len(), 1);
        let row = registry.rows()[0];
        assert_eq!(row.item.detail, "Conectando…");
        assert_eq!(row.elapsed(later), Duration::from_secs(30));
        // Ya no dice que se pueda parar: lo que diga la fuente, manda.
        assert!(!row.item.can_stop);

        // Baja: lo que su fuente deja de contar, ha terminado.
        registry.update(vec![], later);
        assert_eq!(registry.running(), 0);
        let row = registry.rows()[0];
        assert_eq!(row.item.how, How::Done);
        assert_eq!(row.ended, Some(later));
        assert!(row.item.detail.is_empty());

        // Y lo que acabó bien se va solo al cumplir su tiempo.
        registry.update(vec![], later + KEEP_DONE - Duration::from_millis(1));
        assert_eq!(registry.rows().len(), 1);
        registry.update(vec![], later + KEEP_DONE);
        assert!(registry.is_empty());
    }

    /// Otra orden en varios equipos, o la difusión apagada y encendida, antes
    /// de que la fila de la anterior se vaya de la lista.
    #[test]
    fn what_starts_again_counts_its_own_time() {
        let mut registry = Registry::default();
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let running = || vec![Item::new(tunnel(1), "Proxmox")];
        registry.update(running(), at(0));
        registry.update(vec![Item::new(tunnel(1), "Proxmox").done()], at(10));
        assert_eq!(registry.rows()[0].elapsed(at(30)), Duration::from_secs(10));
        registry.update(running(), at(40));
        assert_eq!(registry.rows()[0].elapsed(at(45)), Duration::from_secs(5));

        // Igual si terminó porque su fuente dejó de contarla.
        registry.update(vec![], at(50));
        registry.update(running(), at(55));
        registry.update(running(), at(57));
        assert_eq!(registry.rows().len(), 1);
        assert_eq!(registry.rows()[0].elapsed(at(58)), Duration::from_secs(3));
    }

    #[test]
    fn what_failed_stays_until_it_is_seen() {
        let mut registry = Registry::default();
        let now = Instant::now();
        registry.update(
            vec![Item::new(tunnel(1), "Proxmox").failed("Se perdió la conexión")],
            now,
        );
        assert_eq!(registry.failed(), 1);
        // No se va con el tiempo, por mucho que pase.
        registry.update(vec![], now + KEEP_DONE * 100);
        assert_eq!(registry.failed(), 1);
        assert!(
            matches!(&registry.rows()[0].item.how, How::Failed(why) if why == "Se perdió la conexión")
        );

        // Al quitarlo no vuelve, aunque su fuente siga dándolo por fallido.
        registry.forget(tunnel(1));
        assert!(registry.is_empty());
        registry.update(
            vec![Item::new(tunnel(1), "Proxmox").failed("Se perdió la conexión")],
            now,
        );
        assert!(registry.is_empty());
        // Pero si se vuelve a poner en marcha, sí.
        registry.update(vec![Item::new(tunnel(1), "Proxmox")], now);
        assert_eq!(registry.running(), 1);
    }

    #[test]
    fn what_ended_does_not_come_back_once_it_has_been_seen() {
        let mut registry = Registry::default();
        let now = Instant::now();
        // Una fuente que sigue contando algo que ya terminó (un túnel
        // parado sigue en su gestor, en gris).
        let stopped = || vec![Item::new(tunnel(1), "Proxmox").done()];
        registry.update(stopped(), now);
        assert_eq!(registry.rows().len(), 1);
        // Al cumplir su tiempo se va, y no vuelve por mucho que se cuente.
        registry.update(stopped(), now + KEEP_DONE);
        assert!(registry.is_empty());
        registry.update(stopped(), now + KEEP_DONE * 2);
        assert!(registry.is_empty());
        // Hasta que vuelva a ponerse en marcha.
        registry.update(vec![Item::new(tunnel(1), "Proxmox")], now + KEEP_DONE * 2);
        assert_eq!(registry.running(), 1);
    }

    #[test]
    fn running_rows_are_never_dropped_by_hand() {
        let mut registry = Registry::default();
        let now = Instant::now();
        registry.update(vec![Item::new(tunnel(1), "Proxmox")], now);
        registry.forget(tunnel(1));
        registry.clear_finished();
        assert_eq!(registry.running(), 1);
        assert!(!registry.has_finished());
    }

    #[test]
    fn a_burst_is_one_row_with_its_counter() {
        let mut registry = Registry::default();
        let now = Instant::now();
        // Cien ficheros de una sincronización llegan agrupados por su lote.
        let source = Source::Transfer { tab: 1, batch: 7 };
        registry.update(
            vec![
                Item::new(source, "100 ficheros")
                    .count(100)
                    .bytes(512, 1024),
            ],
            now,
        );
        assert_eq!(registry.rows().len(), 1);
        let row = registry.rows()[0];
        assert_eq!(row.item.count, 100);
        assert_eq!(row.fraction(), Some(0.5));
        // Sin total no hay barra que enseñar.
        registry.update(vec![Item::new(source, "100 ficheros").bytes(10, 0)], now);
        assert_eq!(registry.rows()[0].fraction(), None);
    }

    #[test]
    fn the_list_puts_what_runs_first_and_the_newest_on_top() {
        let mut registry = Registry::default();
        let now = Instant::now();
        // Tres a la vez: el orden de dentro de cada grupo es el de llegada,
        // del más reciente al más antiguo.
        registry.update(vec![Item::new(tunnel(1), "Uno")], now);
        registry.update(
            vec![
                Item::new(tunnel(1), "Uno"),
                Item::new(tunnel(2), "Dos").failed("mal"),
            ],
            now + Duration::from_secs(1),
        );
        registry.update(
            vec![
                Item::new(tunnel(1), "Uno"),
                Item::new(tunnel(2), "Dos").failed("mal"),
                Item::new(tunnel(3), "Tres"),
            ],
            now + Duration::from_secs(2),
        );
        assert_eq!(sources(&registry), vec![tunnel(3), tunnel(1), tunnel(2)]);

        // Lo que acaba bien se va al final, detrás de lo que falló.
        registry.update(
            vec![
                Item::new(tunnel(1), "Uno").done(),
                Item::new(tunnel(2), "Dos").failed("mal"),
                Item::new(tunnel(3), "Tres"),
            ],
            now + Duration::from_secs(3),
        );
        assert_eq!(sources(&registry), vec![tunnel(3), tunnel(2), tunnel(1)]);
    }

    #[test]
    fn the_list_does_not_grow_without_end() {
        let mut registry = Registry::default();
        let now = Instant::now();
        // Muchas terminadas: se quedan las más recientes.
        for n in 0..(MAX_ROWS as u128 + 50) {
            let at = now + Duration::from_millis(n as u64);
            registry.update(vec![Item::new(tunnel(n), "Algo").failed("mal")], at);
        }
        assert_eq!(registry.rows().len(), MAX_ROWS);
        assert!(registry.rows().iter().all(|row| row.ended.is_some()));
        // Y lo que está en marcha no se tira aunque sobre sitio.
        let live: Vec<Item> = (1000..1000 + MAX_ROWS as u128 + 20)
            .map(|n| Item::new(tunnel(n), "Algo"))
            .collect();
        let count = live.len();
        registry.update(live, now + Duration::from_secs(1));
        assert_eq!(registry.running(), count);
        registry.clear_finished();
        assert_eq!(registry.rows().len(), count);
    }

    #[test]
    fn server_text_is_cut_before_it_is_shown() {
        let nasty = format!("/srv/\u{202e}oops\n\tx{}", "y".repeat(400));
        let item = Item::new(Source::Checks, &nasty).failed(&nasty);
        assert!(!item.what.contains('\n') && !item.what.contains('\u{202e}'));
        assert!(item.what.chars().count() <= MAX_TEXT + 1);
        let How::Failed(why) = &item.how else {
            panic!("tenía que ser un fallo");
        };
        assert!(why.chars().count() <= MAX_TEXT + 1);
    }

    #[test]
    fn how_long_it_has_been_running() {
        assert_eq!(elapsed_label(Duration::from_secs(0)), "0 s");
        assert_eq!(elapsed_label(Duration::from_secs(59)), "59 s");
        assert_eq!(elapsed_label(Duration::from_secs(60)), "1 min");
        assert_eq!(elapsed_label(Duration::from_secs(3599)), "59 min");
        assert_eq!(elapsed_label(Duration::from_secs(3600)), "1 h 0 min");
        assert_eq!(elapsed_label(Duration::from_secs(7_500)), "2 h 5 min");
    }

    #[test]
    fn when_to_paint_again() {
        let mut registry = Registry::default();
        let now = Instant::now();
        registry.update(vec![Item::new(tunnel(1), "Uno")], now);
        // Con todo en marcha, nada que esperar.
        assert_eq!(registry.next_repaint(now), None);
        registry.update(vec![Item::new(tunnel(1), "Uno").done()], now);
        assert_eq!(registry.next_repaint(now), Some(KEEP_DONE));
        assert_eq!(
            registry.next_repaint(now + KEEP_DONE / 2),
            Some(KEEP_DONE / 2)
        );
        // Un fallo no se va solo: no hace falta pintar por él.
        registry.update(vec![Item::new(tunnel(1), "Uno").failed("mal")], now);
        assert_eq!(registry.next_repaint(now), None);
    }
}
