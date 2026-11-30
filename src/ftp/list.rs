//! Listados de carpetas: `MLSD` (RFC 3659), con datos pensados para
//! máquinas, y `LIST`, que es lo que escriba el servidor (casi siempre como
//! `ls -l` de Unix, a veces como el `dir` de Windows/IIS).
//!
//! El texto llega del servidor y no es de fiar: las líneas que no se
//! entienden o son demasiado largas se descartan, hay un número máximo de
//! entradas y los nombres que no podrían ser un nombre de fichero (vacíos,
//! `.`, `..`, con `/` o saltos de línea) no pasan.

use chrono::{Datelike, NaiveDate, NaiveDateTime, TimeZone, Utc};

use crate::sftp::fs::{Entry, Kind, Meta};

/// Entradas como mucho de un listado.
pub const MAX_ENTRIES: usize = 100_000;
/// Las líneas más largas se descartan.
pub const MAX_LINE: usize = 4096;

/// Interpreta un listado entero (`mlsd`: de `MLSD`; si no, de `LIST`).
/// `now` (segundos Unix) sirve para deducir el año de las fechas de `LIST`
/// que solo dan día y hora.
pub fn parse_listing(data: &[u8], mlsd: bool, now: i64) -> Vec<Entry> {
    let mut entries = vec![];
    for line in data.split(|&b| b == b'\n') {
        if entries.len() >= MAX_ENTRIES {
            break;
        }
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() || line.len() > MAX_LINE {
            continue;
        }
        let line = String::from_utf8_lossy(line);
        let entry = if mlsd {
            parse_mlsd_line(&line)
        } else {
            parse_list_line(&line, now)
        };
        if let Some(entry) = entry {
            entries.push(entry);
        }
    }
    entries
}

/// El nombre puede ser el de un fichero de la carpeta.
fn valid_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\0', '\r', '\n'])
}

// --- MLSD -----------------------------------------------------------------

/// Una línea de `MLSD` (o de la respuesta a `MLST`):
/// `type=file;size=12;modify=20240131120000; nombre con espacios`.
pub fn parse_mlsd_line(line: &str) -> Option<Entry> {
    let (meta, name) = parse_facts(line)?;
    // `MLST` responde con la ruta entera: vale el último tramo.
    let name = name
        .strip_prefix('/')
        .map_or(name, |n| n.rsplit('/').next().unwrap_or(n));
    valid_name(name).then(|| Entry {
        name: name.to_string(),
        meta,
    })
}

/// Lo que dice de un fichero la respuesta a `MLST` (su línea de datos).
pub fn parse_mlst(reply: &super::reply::Reply) -> Option<Meta> {
    // La línea de los datos empieza por un espacio; las demás son texto.
    reply
        .lines
        .iter()
        .filter_map(|line| line.strip_prefix(' '))
        .find_map(|line| parse_facts(line).map(|(meta, _)| meta))
}

/// Los datos de una línea de `MLSD`/`MLST` y el nombre que los sigue.
fn parse_facts(line: &str) -> Option<(Meta, &str)> {
    let (facts, name) = split_facts(line)?;
    let mut kind = None;
    let mut meta = Meta {
        kind: Kind::Other,
        size: None,
        mtime: None,
        permissions: None,
        exact_mtime: true,
    };
    for (fact, value) in facts {
        match fact.to_ascii_lowercase().as_str() {
            "type" => {
                let value = value.to_ascii_lowercase();
                kind = Some(match value.as_str() {
                    "file" => Kind::File,
                    "dir" => Kind::Dir,
                    // La propia carpeta y la de arriba no son entradas.
                    "cdir" | "pdir" => return None,
                    v if v.starts_with("os.unix=slink") || v.starts_with("os.unix=symlink") => {
                        Kind::Symlink
                    }
                    _ => Kind::Other,
                });
            }
            "size" | "sizd" => meta.size = value.parse().ok(),
            "modify" => meta.mtime = parse_timestamp(value),
            "unix.mode" => {
                meta.permissions = u32::from_str_radix(value, 8).ok().map(|m| m & 0o7777);
            }
            _ => {}
        }
    }
    meta.kind = kind?;
    Some((meta, name))
}

/// Separa los datos (`dato=valor;` repetido) del nombre, que va tras un
/// espacio. Un valor puede llevar espacios; un `;` lo termina.
fn split_facts(line: &str) -> Option<(Vec<(&str, &str)>, &str)> {
    let mut facts = vec![];
    let mut rest = line;
    loop {
        if let Some(name) = rest.strip_prefix(' ') {
            return Some((facts, name));
        }
        let end = rest.find(';')?;
        let (fact, value) = rest[..end].split_once('=')?;
        facts.push((fact, value));
        rest = &rest[end + 1..];
        if facts.len() > 32 {
            return None;
        }
    }
}

/// `AAAAMMDDHHMMSS`, quizá con fracción (`.123`), en UTC (como lo dan
/// `MDTM` y `MLSD`).
pub fn parse_timestamp(text: &str) -> Option<u32> {
    let text = text.trim();
    let whole = text.split('.').next()?;
    if whole.len() != 14 || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let time = NaiveDateTime::parse_from_str(whole, "%Y%m%d%H%M%S").ok()?;
    u32::try_from(time.and_utc().timestamp()).ok()
}

/// La fecha en el formato de `MFMT`/`MDTM` (`AAAAMMDDHHMMSS`, UTC).
pub fn format_timestamp(secs: u32) -> Option<String> {
    let time = Utc.timestamp_opt(i64::from(secs), 0).single()?;
    Some(time.format("%Y%m%d%H%M%S").to_string())
}

// --- LIST -----------------------------------------------------------------

/// Una línea de `LIST`, en el formato de Unix o en el de Windows.
pub fn parse_list_line(line: &str, now: i64) -> Option<Entry> {
    let first = line.trim_start().chars().next()?;
    if first.is_ascii_digit() {
        parse_dos(line)
    } else {
        parse_unix(line, now)
    }
}

/// Palabras de una línea con su posición, para poder cortar el nombre
/// tal cual (con sus espacios).
fn words(line: &str) -> Vec<(usize, &str)> {
    let mut out = vec![];
    let mut start = None;
    for (i, c) in line.char_indices() {
        match (c.is_whitespace(), start) {
            (true, Some(s)) => {
                out.push((s, &line[s..i]));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
        if out.len() > 64 {
            break;
        }
    }
    if let Some(s) = start {
        out.push((s, &line[s..]));
    }
    out
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

fn month(word: &str) -> Option<u32> {
    let word = word.to_ascii_lowercase();
    MONTHS.iter().position(|m| *m == word).map(|i| i as u32 + 1)
}

fn hour_minute(word: &str) -> Option<(u32, u32)> {
    let (h, m) = word.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60 && word.len() <= 5).then_some((h, m))
}

/// `drwxr-xr-x  2 ana  ana  4096 Jan 31 12:34 nombre` y variantes (sin
/// grupo, con `+` o `@` tras los permisos, fechas `2024-01-31 12:34`…).
fn parse_unix(line: &str, now: i64) -> Option<Entry> {
    let words = words(line);
    let (_, perms) = *words.first()?;
    let mut chars = perms.chars();
    let kind = match chars.next()? {
        'd' => Kind::Dir,
        '-' => Kind::File,
        'l' => Kind::Symlink,
        'b' | 'c' | 'p' | 's' | 'D' => Kind::Other,
        _ => return None,
    };
    let bits: String = chars.by_ref().take(9).collect();
    let rest: String = chars.collect();
    if bits.chars().count() != 9
        || !bits.chars().all(|c| "rwxsStTl-".contains(c))
        || !rest.chars().all(|c| "+@.".contains(c))
    {
        return None;
    }
    let permissions = crate::sftp::parse_mode(&format!("-{bits}")).map(|m| m & 0o7777);

    // La fecha: «mes día hora|año» o «AAAA-MM-DD [HH:MM]».
    let (date_at, date_end, mtime, exact) = (1..words.len()).find_map(|i| {
        let (_, word) = words[i];
        if let Some(m) = month(word) {
            let (_, day) = *words.get(i + 1)?;
            let (end, third) = *words.get(i + 2)?;
            let day: u32 = day.parse().ok()?;
            let date_end = end + third.len();
            if let Some((h, min)) = hour_minute(third) {
                // Sin año: el de los últimos doce meses.
                let year = Utc.timestamp_opt(now, 0).single()?.year();
                let at = |year| timestamp(year, m, day, h, min);
                let mut secs = at(year)?;
                if secs > now + 2 * 86_400 {
                    secs = at(year - 1)?;
                }
                Some((i, date_end, Some(secs), false))
            } else if third.len() == 4 {
                let year: i32 = third.parse().ok()?;
                Some((i, date_end, timestamp(year, m, day, 0, 0), false))
            } else {
                None
            }
        } else if word.len() == 10 && word.as_bytes()[4] == b'-' && word.as_bytes()[7] == b'-' {
            let date = NaiveDate::parse_from_str(word, "%Y-%m-%d").ok()?;
            let (end, time) = match words.get(i + 1) {
                Some((at, t)) if hour_minute(t).is_some() => (at + t.len(), Some(*t)),
                _ => (words[i].0 + word.len(), None),
            };
            let (h, min) = time.and_then(hour_minute).unwrap_or((0, 0));
            let secs = timestamp(date.year(), date.month(), date.day(), h, min);
            Some((i, end, secs, false))
        } else {
            None
        }
    })?;
    // Lo que va delante de la fecha es el tamaño.
    if date_at < 2 {
        return None;
    }
    let size = words[date_at - 1].1.parse::<u64>().ok();
    // El nombre va tras un único espacio (o tabulador) después de la fecha.
    let after = &line[date_end..];
    let mut name = after.get(1..).unwrap_or("");
    if kind == Kind::Symlink
        && let Some((link, _target)) = name.split_once(" -> ")
    {
        name = link;
    }
    valid_name(name).then(|| Entry {
        name: name.to_string(),
        meta: Meta {
            kind,
            size,
            mtime: mtime.and_then(|s| u32::try_from(s).ok()),
            permissions,
            exact_mtime: exact,
        },
    })
}

fn timestamp(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Option<i64> {
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    Some(date.and_hms_opt(hour, minute, 0)?.and_utc().timestamp())
}

/// `01-31-24  12:34PM       <DIR>          nombre` o con el tamaño en lugar
/// de `<DIR>` (IIS y otros servidores de Windows).
fn parse_dos(line: &str) -> Option<Entry> {
    let words = words(line);
    if words.len() < 4 {
        return None;
    }
    let (_, date) = words[0];
    let (_, time) = words[1];
    let (size_at, size_word) = words[2];
    let mut parts = date.split(['-', '/']);
    let (m, d, y) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (m, d): (u32, u32) = (m.parse().ok()?, d.parse().ok()?);
    let year: i32 = match y.len() {
        2 => {
            let y: i32 = y.parse().ok()?;
            if y < 70 { 2000 + y } else { 1900 + y }
        }
        4 => y.parse().ok()?,
        _ => return None,
    };
    let upper = time.to_ascii_uppercase();
    let (clock, pm) = match (upper.strip_suffix("PM"), upper.strip_suffix("AM")) {
        (Some(c), _) => (c.to_string(), Some(true)),
        (_, Some(c)) => (c.to_string(), Some(false)),
        _ => (upper.clone(), None),
    };
    let (mut h, min) = hour_minute(&clock)?;
    match pm {
        Some(true) if h < 12 => h += 12,
        Some(false) if h == 12 => h = 0,
        _ => {}
    }
    let (kind, size) = if size_word.eq_ignore_ascii_case("<DIR>") {
        (Kind::Dir, None)
    } else {
        let digits: String = size_word
            .chars()
            .filter(|c| *c != ',' && *c != '.')
            .collect();
        (Kind::File, Some(digits.parse::<u64>().ok()?))
    };
    // El nombre: lo que sigue a la columna del tamaño, sin los espacios de
    // relleno.
    let name = line[size_at + size_word.len()..].trim_start();
    let mtime = u32::try_from(timestamp(year, m, d, h, min)?).ok();
    valid_name(name).then(|| Entry {
        name: name.to_string(),
        meta: Meta {
            kind,
            size,
            mtime,
            permissions: None,
            exact_mtime: false,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2024-06-15 12:00:00 UTC.
    const NOW: i64 = 1_718_452_800;

    fn one(line: &str) -> Entry {
        parse_list_line(line, NOW).unwrap_or_else(|| panic!("no se entiende {line:?}"))
    }

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> Option<u32> {
        timestamp(y, m, d, h, min).map(|s| s as u32)
    }

    #[test]
    fn unix_listing() {
        let e = one("drwxr-xr-x    2 1000     1000         4096 Jun 01 09:30 carpeta");
        assert_eq!((e.name.as_str(), e.meta.kind), ("carpeta", Kind::Dir));
        assert_eq!(e.meta.permissions, Some(0o755));
        assert_eq!(e.meta.mtime, at(2024, 6, 1, 9, 30));
        assert!(!e.meta.exact_mtime);

        // Nombre con espacios (también al principio y al final).
        let e = one("-rw-r--r--   1 ana grupo  1234 Jan 31  2023  un  nombre raro ");
        assert_eq!(e.name, " un  nombre raro ");
        assert_eq!((e.meta.kind, e.meta.size), (Kind::File, Some(1234)));
        assert_eq!(e.meta.mtime, at(2023, 1, 31, 0, 0));

        // Fecha sin año de hace más de medio año: es del año pasado.
        let e = one("-rw-r--r-- 1 ana ana 5 Dec 24 18:00 navidad.txt");
        assert_eq!(e.meta.mtime, at(2023, 12, 24, 18, 0));

        // Enlace: el nombre es el del enlace, no su destino.
        let e = one("lrwxrwxrwx 1 root root 7 Feb  3 10:00 actual -> v1.2/a b");
        assert_eq!((e.name.as_str(), e.meta.kind), ("actual", Kind::Symlink));

        // Sin grupo, con ACL («+»), setuid y sticky.
        let e = one("-rwsr-xr-x+ 1 root 54256 Mar  1  2020 passwd");
        assert_eq!(e.meta.permissions, Some(0o4755));
        let e = one("drwxrwxrwt 10 root root 4096 Jun 15 11:59 tmp");
        assert_eq!(e.meta.permissions, Some(0o1777));

        // Dispositivos: tamaño «4, 1»; no son ficheros normales.
        let e = one("crw-rw---- 1 root tty 4, 1 Jun 14 08:00 tty1");
        assert_eq!(e.meta.kind, Kind::Other);

        // Fechas ISO (algunos servidores).
        let e = one("-rw-r--r-- 1 ana ana 10 2024-02-29 23:59 bisiesto");
        assert_eq!(e.meta.mtime, at(2024, 2, 29, 23, 59));
        assert_eq!(e.name, "bisiesto");
    }

    #[test]
    fn dos_listing() {
        let e = one("01-31-24  12:34PM       <DIR>          Mis documentos");
        assert_eq!(
            (e.name.as_str(), e.meta.kind),
            ("Mis documentos", Kind::Dir)
        );
        assert_eq!(e.meta.mtime, at(2024, 1, 31, 12, 34));
        let e = one("12-01-1999  09:05AM             1,234,567 viejo.zip");
        assert_eq!((e.meta.kind, e.meta.size), (Kind::File, Some(1_234_567)));
        assert_eq!(e.meta.mtime, at(1999, 12, 1, 9, 5));
        let e = one("06-15-24  12:10AM  7 medianoche.txt");
        assert_eq!(e.meta.mtime, at(2024, 6, 15, 0, 10));
    }

    #[test]
    fn mlsd_listing() {
        let e =
            parse_mlsd_line("type=file;size=12;modify=20240131120000.123;UNIX.mode=0640; a b;c")
                .unwrap();
        assert_eq!(e.name, "a b;c");
        assert_eq!((e.meta.kind, e.meta.size), (Kind::File, Some(12)));
        assert_eq!(e.meta.mtime, at(2024, 1, 31, 12, 0));
        assert_eq!(e.meta.permissions, Some(0o640));
        assert!(e.meta.exact_mtime);

        let e = parse_mlsd_line("Type=dir;Modify=20200101000000;Perm=flcdmpe; sub").unwrap();
        assert_eq!(e.meta.kind, Kind::Dir);
        let e = parse_mlsd_line("type=OS.unix=slink:/etc/x;size=6; enlace").unwrap();
        assert_eq!(e.meta.kind, Kind::Symlink);
        // Valores con espacios.
        let e = parse_mlsd_line("type=file;UNIX.owner=un usuario;size=1; f").unwrap();
        assert_eq!((e.name.as_str(), e.meta.size), ("f", Some(1)));
        // La carpeta actual y la superior no son entradas.
        assert!(parse_mlsd_line("type=cdir;modify=20200101000000; .").is_none());
        assert!(parse_mlsd_line("type=pdir; ..").is_none());
        // Sin tipo, sin espacio o sin «=», no vale.
        assert!(parse_mlsd_line("size=1; sin-tipo").is_none());
        assert!(parse_mlsd_line("type=file;size=1;nombre").is_none());
        assert!(parse_mlsd_line("type;size=1; x").is_none());
        // `MLST` responde con la ruta entera: vale el último tramo.
        let e = parse_mlsd_line("type=file;size=3; /srv/datos/f.txt").unwrap();
        assert_eq!(e.name, "f.txt");
        let reply = crate::ftp::reply::Reply {
            code: 250,
            lines: vec![
                "Listing /".into(),
                " type=dir;modify=20200101000000; /".into(),
                "End".into(),
            ],
        };
        assert_eq!(parse_mlst(&reply).map(|m| m.kind), Some(Kind::Dir));
    }

    #[test]
    fn dangerous_names_and_garbage_are_dropped() {
        for line in [
            "drwxr-xr-x 2 a a 4096 Jun 01 09:30 .",
            "drwxr-xr-x 2 a a 4096 Jun 01 09:30 ..",
            "-rw-r--r-- 1 a a 1 Jun 01 09:30 ../../etc/passwd",
            "-rw-r--r-- 1 a a 1 Jun 01 09:30 a/b",
            "-rw-r--r-- 1 a a 1 Jun 01 09:30 ",
            "total 128",
            "basura sin sentido",
            "-rw-r--r-- 1 a a 1 Foo 01 09:30 x",
            "-rw-r--r-- 1 a a 1 Jun 99 09:30 x",
            "-rw-r--r-- 1 a a 1 Jun 01 29:30 x",
            "-rwxrwxrwxrwx 1 a a 1 Jun 01 09:30 x",
            "?rw-r--r-- 1 a a 1 Jun 01 09:30 x",
            "13-45-24  12:34PM  1 x",
            "01-31-24  25:34PM  1 x",
            "\u{0}\u{1}\u{2}",
        ] {
            assert!(parse_list_line(line, NOW).is_none(), "{line:?}");
        }
        assert!(parse_mlsd_line("type=file; a/b").is_none());
        assert!(parse_mlsd_line("type=file; ..").is_none());
    }

    #[test]
    fn listings_are_bounded() {
        let mut data = Vec::new();
        data.extend_from_slice(b"total 3\r\n");
        data.extend_from_slice(b"-rw-r--r-- 1 a a 1 Jun 01 09:30 bueno\r\n");
        // Una línea enorme (posible ataque) se descarta entera.
        data.extend_from_slice(b"-rw-r--r-- 1 a a 1 Jun 01 09:30 ");
        data.extend_from_slice(&vec![b'x'; MAX_LINE * 2]);
        data.extend_from_slice(b"\r\n");
        // Bytes que no son UTF-8: se leen sin romper nada.
        data.extend_from_slice(b"-rw-r--r-- 1 a a 1 Jun 01 09:30 caf\xe9\n");
        data.extend_from_slice(b"\xff\xfe\x00 basura\n");
        let entries = parse_listing(&data, false, NOW);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["bueno", "caf\u{fffd}"]);

        let line = b"type=file;size=1; f\r\n".repeat(MAX_ENTRIES + 10);
        assert_eq!(parse_listing(&line, true, NOW).len(), MAX_ENTRIES);
    }

    #[test]
    fn timestamps() {
        assert_eq!(parse_timestamp("20240131120000"), at(2024, 1, 31, 12, 0));
        assert_eq!(parse_timestamp("19700101000001.5"), Some(1));
        for bad in [
            "2024013112000",
            "2024013112000x",
            "20241331120000",
            "",
            "abc",
        ] {
            assert_eq!(parse_timestamp(bad), None, "{bad:?}");
        }
        assert_eq!(format_timestamp(1).as_deref(), Some("19700101000001"));
        let t = at(2024, 2, 29, 23, 59).unwrap();
        assert_eq!(parse_timestamp(&format_timestamp(t).unwrap()), Some(t));
    }
}
