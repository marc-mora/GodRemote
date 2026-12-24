//! Direcciones IP y MAC en una línea de texto, para las reglas de resaltado
//! que vienen preparadas.
//!
//! Se buscan carácter a carácter, y no con una expresión regular, porque lo
//! que decide es lo que hay alrededor: una hora, la huella de una clave, un
//! UUID o un `std::vec` llevan dentro trozos que parecen una dirección y no
//! lo son. ([`crate::mask::ip_at`] también reconoce direcciones, pero para
//! taparlas: allí, ante la duda, se tapa; aquí, no se pinta.)

use std::net::Ipv6Addr;
use std::ops::Range;

use super::is_word_char;

/// Qué direcciones IP busca una regla.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ips {
    Both,
    V4,
    V6,
}

/// Lo más larga que puede ser una IPv6 escrita, con una IPv4 al final.
const MAX_V6_CHARS: usize = 45;

/// Las direcciones IP de `line`, en orden y sin pisarse, con su «/24» o su
/// «%eth0» si los llevan.
pub fn ips(line: &[char], which: Ips) -> Vec<Range<usize>> {
    let mut found = vec![];
    let mut at = 0;
    while at < line.len() {
        let v6 = (which != Ips::V4).then(|| ipv6_at(line, at)).flatten();
        let end = v6.or_else(|| (which != Ips::V6).then(|| ipv4_at(line, at)).flatten());
        match end {
            Some(end) => {
                found.push(at..end);
                at = end;
            }
            None => at += 1,
        }
    }
    found
}

/// Las direcciones MAC de `line`, en orden y sin pisarse.
pub fn macs(line: &[char]) -> Vec<Range<usize>> {
    let mut found = vec![];
    let mut at = 0;
    while at < line.len() {
        if let Some(end) = netfilter_field(line, at) {
            // Doce grupos: la de destino y la de origen.
            found.extend([at..at + 17, at + 18..at + 35]);
            at = end;
        } else if let Some(end) = mac_at(line, at) {
            found.push(at..end);
            at = end;
        } else {
            at += 1;
        }
    }
    found
}

fn is_word(c: Option<&char>) -> bool {
    c.is_some_and(|c| is_word_char(*c))
}

fn is_digit(c: Option<&char>) -> bool {
    c.is_some_and(char::is_ascii_digit)
}

/// El carácter que hay `n` puestos antes de `at`.
fn before(line: &[char], at: usize, n: usize) -> Option<&char> {
    at.checked_sub(n).and_then(|at| line.get(at))
}

/// Cuántos caracteres seguidos cumplen `test` desde `at`, sin contar más
/// de `max`.
fn run(line: &[char], at: usize, max: usize, test: impl Fn(&char) -> bool) -> usize {
    line.iter()
        .skip(at)
        .take(max)
        .take_while(|c| test(c))
        .count()
}

/// Lo que empieza en `at` va pegado a lo de antes: a una letra, a otra
/// cifra, o a un punto que viene de algo más largo («v1.2.3.4»).
fn glued(line: &[char], at: usize) -> bool {
    let previous = before(line, at, 1);
    is_word(previous) || (previous == Some(&'.') && is_word(before(line, at, 2)))
}

/// Dónde acaba la IPv4 que empieza en `start`, si hay una.
fn ipv4_at(line: &[char], start: usize) -> Option<usize> {
    if !is_digit(line.get(start)) || glued(line, start) {
        return None;
    }
    let mut end = octet(line, start)?;
    for _ in 0..3 {
        if line.get(end) != Some(&'.') {
            return None;
        }
        end = octet(line, end + 1)?;
    }
    if is_word(line.get(end)) {
        return None;
    }
    // Un quinto número es de otra cosa (una versión, un OID)…
    if line.get(end) == Some(&'.') && is_digit(line.get(end + 1)) {
        return dump_port(line, start, end).then_some(end);
    }
    Some(prefix_length(line, end, 32))
}

/// Un número de 0 a 255 sin ceros delante: dónde acaba.
fn octet(line: &[char], start: usize) -> Option<usize> {
    let digits = run(line, start, 4, char::is_ascii_digit);
    let value = number(line, start, digits);
    let valid = matches!(digits, 1..=3) && value <= 255 && (digits == 1 || line[start] != '0');
    valid.then_some(start + digits)
}

/// Lo que valen `digits` cifras (pocas) desde `start`.
fn number(line: &[char], start: usize, digits: usize) -> u32 {
    line[start..start + digits]
        .iter()
        .filter_map(|c| c.to_digit(10))
        .fold(0, |value, digit| value * 10 + digit)
}

/// `end`, o donde acabe la longitud de red («/24») si va detrás.
fn prefix_length(line: &[char], end: usize, max: u32) -> usize {
    if line.get(end) != Some(&'/') {
        return end;
    }
    let digits = run(line, end + 1, 4, char::is_ascii_digit);
    let close = end + 1 + digits;
    let valid = matches!(digits, 1..=3)
        && number(line, end + 1, digits) <= max
        && !is_word(line.get(close));
    if valid { close } else { end }
}

/// …salvo que sea el puerto como lo escribe tcpdump, pegado a la dirección
/// con un punto: «IP 10.0.0.7.51514 > 10.0.0.1.53: …». `dot` es ese punto.
fn dump_port(line: &[char], start: usize, dot: usize) -> bool {
    let digits = run(line, dot + 1, 6, char::is_ascii_digit);
    let end = dot + 1 + digits;
    matches!(digits, 1..=5)
        && (line[end..].starts_with(&[' ', '>'])
            || (line[..start].ends_with(&['>', ' ']) && line.get(end) == Some(&':')))
}

/// Dónde acaba la IPv6 que empieza en `start`, si hay una.
fn ipv6_at(line: &[char], start: usize) -> Option<usize> {
    let part = |c: &char| c.is_ascii_hexdigit() || *c == ':';
    if !line.get(start).is_some_and(part)
        || glued(line, start)
        || before(line, start, 1) == Some(&':')
    {
        return None;
    }
    // (Un poco más de lo que puede medir: si se pasa, no es una dirección.)
    let length = run(line, start, MAX_V6_CHARS + 5, |c| part(c) || *c == '.');
    let mut end = start + length;
    // Los puntos del final son de la frase…
    while end > start && line[end - 1] == '.' {
        end -= 1;
    }
    let valid = |end: usize| {
        let text = &line[start..end];
        text.len() <= MAX_V6_CHARS
            && text.iter().filter(|c| **c == ':').count() >= 2
            && String::from_iter(text).parse::<Ipv6Addr>().is_ok()
    };
    if !valid(end) {
        let last_dot = line[start..end].iter().rposition(|c| *c == '.');
        if end > start && line[end - 1] == ':' && valid(end - 1) {
            // …y los dos puntos, también («via fe80::1:»).
            end -= 1;
        } else {
            let dot = start + last_dot?;
            return (dump_port(line, start, dot) && valid(dot)).then_some(dot);
        }
    }
    let text = &line[start..end];
    // Sin ninguna cifra son palabras («abc::def», «dead::beef»), y ocho
    // grupos de dos cifras son otra clase de dirección (una EUI-64).
    let words = !text.iter().any(char::is_ascii_digit);
    let groups: Vec<&[char]> = text.split(|c| *c == ':').collect();
    let eui64 = groups.len() == 8 && groups.iter().all(|g| matches!(g.len(), 1..=2));
    if is_word(line.get(end)) || words || eui64 {
        return None;
    }
    if line.get(end) == Some(&'%') {
        // La interfaz: «fe80::1%eth0».
        let zone = |c: &char| is_word_char(*c) || matches!(c, '-' | '.');
        let mut close = end + 1 + run(line, end + 1, 32, zone);
        while matches!(line[close - 1], '-' | '.') {
            close -= 1;
        }
        if close > end + 1 {
            end = close;
        }
    }
    Some(prefix_length(line, end, 128))
}

/// Dónde acaba la MAC que empieza en `start`, si hay una: seis grupos de
/// dos cifras («00:1a:2b:3c:4d:5e», «00-1A-2B-3C-4D-5E») o tres de cuatro
/// («001a.2b3c.4d5e»).
fn mac_at(line: &[char], start: usize) -> Option<usize> {
    if is_word(before(line, start, 1)) {
        return None;
    }
    let (end, separator) = groups(line, start, 6, 1, 2, [':', '-'])
        .filter(|(end, separator)| match end - start - 5 {
            12 => true,
            // Como las escribe macOS, sin el cero de delante de cada grupo
            // («0:1c:42:0:0:8»). Todos de una cifra ya sería una lista.
            digits => *separator == ':' && digits > 6,
        })
        .or_else(|| groups(line, start, 3, 4, 4, ['.', '-']))?;
    let hex = |c: Option<&char>| c.is_some_and(char::is_ascii_hexdigit);
    // Con más grupos detrás es otra cosa: una huella, un UUID, una EUI-64.
    let next = line.get(end + 1);
    let longer = line.get(end) == Some(&separator)
        && (hex(next) || (separator == ':' && next == Some(&':')));
    if is_word(line.get(end)) || longer || follows_a_group(line, start, separator) {
        return None;
    }
    Some(end)
}

/// `count` grupos de cifras hexadecimales, de `min` a `max` cada uno, con
/// el mismo separador entre todos: dónde acaban y cuál es.
fn groups(
    line: &[char],
    start: usize,
    count: usize,
    min: usize,
    max: usize,
    separators: [char; 2],
) -> Option<(usize, char)> {
    let separator = *line
        .iter()
        .skip(start)
        .take(max + 1)
        .find(|c| separators.contains(c))?;
    let mut at = start;
    for n in 0..count {
        if n > 0 {
            if line.get(at) != Some(&separator) {
                return None;
            }
            at += 1;
        }
        let digits = run(line, at, max + 1, char::is_ascii_hexdigit);
        if digits < min || digits > max {
            return None;
        }
        at += digits;
    }
    Some((at, separator))
}

/// Delante de `start` hay otro grupo de lo mismo («01:» y luego la MAC), y
/// no un rótulo («MAC:») ni el principio de la frase.
fn follows_a_group(line: &[char], start: usize, separator: char) -> bool {
    if before(line, start, 1) != Some(&separator) {
        return false;
    }
    let word: Vec<&char> = line[..start - 1]
        .iter()
        .rev()
        .take_while(|c| is_word_char(**c))
        .collect();
    if separator == ':' {
        // («::» es de una IPv6.)
        before(line, start, 2) == Some(&':')
            || (!word.is_empty() && word.iter().all(|c| c.is_ascii_hexdigit()))
    } else {
        !word.is_empty()
    }
}

/// El campo «MAC=» de los registros de iptables y nftables: destino, origen
/// y dos cifras más con el tipo de paquete, catorce grupos seguidos. Dónde
/// acaba, si `start` es donde empieza.
fn netfilter_field(line: &[char], start: usize) -> Option<usize> {
    if !line[..start].ends_with(&['M', 'A', 'C', '=']) {
        return None;
    }
    let (end, _) = groups(line, start, 14, 2, 2, [':', ':'])?;
    (!is_word(line.get(end)) && line.get(end) != Some(&':')).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo que se encuentra en `text`: IPv4, IPv6 y MAC.
    fn found(text: &str) -> [Vec<String>; 3] {
        let line: Vec<char> = text.chars().collect();
        let texts = |ranges: Vec<Range<usize>>| -> Vec<String> {
            ranges
                .into_iter()
                .map(|r| line[r].iter().collect())
                .collect()
        };
        // Las dos a la vez dan lo mismo que cada una por su lado, salvo la
        // IPv4 que va dentro de una IPv6.
        let both = texts(ips(&line, Ips::Both));
        let v6 = texts(ips(&line, Ips::V6));
        let v4 = texts(ips(&line, Ips::V4));
        assert!(v6.iter().all(|ip| both.contains(ip)), "{text}: {both:?}");
        assert!(
            v4.iter()
                .all(|ip| both.iter().any(|b| b.contains(ip.as_str()))),
            "{text}: {both:?}"
        );
        [v4, v6, texts(macs(&line))]
    }

    #[track_caller]
    fn check(text: &str, v4: &[&str], v6: &[&str], mac: &[&str]) {
        let seen = found(text);
        assert_eq!(seen[0], v4, "IPv4 de {text:?}");
        assert_eq!(seen[1], v6, "IPv6 de {text:?}");
        assert_eq!(seen[2], mac, "MAC de {text:?}");
    }

    /// Las líneas con las que se probó la idea.
    #[test]
    fn ipv4_addresses_and_what_only_looks_like_one() {
        check(
            "upstream 10.0.3.7:8080 connection refused",
            &["10.0.3.7"],
            &[],
            &[],
        );
        check(
            "inet 192.168.1.5/24 brd 192.168.1.255 scope",
            &["192.168.1.5/24", "192.168.1.255"],
            &[],
            &[],
        );
        check(
            "addr:192.168.1.5  Bcast:192.168.1.255",
            &["192.168.1.5", "192.168.1.255"],
            &[],
            &[],
        );
        check("10.0.0.1-10.0.0.9", &["10.0.0.1", "10.0.0.9"], &[], &[]);
        check(
            "from=<1.2.3.4>, ip=1.2.3.4;",
            &["1.2.3.4", "1.2.3.4"],
            &[],
            &[],
        );
        // Una versión de cuatro números no se distingue de una dirección,
        // salvo que lleve algo pegado.
        check("version 1.2.3.4 y v1.2.3.4", &["1.2.3.4"], &[], &[]);
        check("GodApp-1.2.3.4-5.el8.x86_64", &["1.2.3.4"], &[], &[]);
        check("1.2.3.4.5 y 256.1.1.1 y 10.0.0", &[], &[], &[]);
        check("visita 10.0.0.1.", &["10.0.0.1"], &[], &[]);
        check("010.001.002.003", &[], &[], &[]);
        check("ip-10-0-3-7.ec2.internal", &[], &[], &[]);
        // Y otras.
        check(
            "0.0.0.0/0 via 10.0.0.1...",
            &["0.0.0.0/0", "10.0.0.1"],
            &[],
            &[],
        );
        check(
            "10.0.0.0/33 10.0.0.0/8b",
            &["10.0.0.0", "10.0.0.0"],
            &[],
            &[],
        );
        check(
            "10.0.0.0/255.255.255.0",
            &["10.0.0.0", "255.255.255.0"],
            &[],
            &[],
        );
        check("/var/log/red/10.0.0.1.log", &["10.0.0.1"], &[], &[]);
        check("iso.3.6.1.4.1.2021.10.1.3.1", &[], &[], &[]);
        check("10.0.0.1_viejo y a10.0.0.1", &[], &[], &[]);
    }

    #[test]
    fn ipv6_addresses_and_what_only_looks_like_one() {
        check(
            "inet6 fe80::1a2b:3cff:fe4d:5e6f%eth0/64 scope link",
            &[],
            &["fe80::1a2b:3cff:fe4d:5e6f%eth0/64"],
            &[],
        );
        check("[::1]:8080 y ::1", &[], &["::1", "::1"], &[]);
        check(
            "2001:db8::/32 via fe80::1:",
            &[],
            &["2001:db8::/32", "fe80::1"],
            &[],
        );
        check(
            "::ffff:192.0.2.1",
            &["192.0.2.1"],
            &["::ffff:192.0.2.1"],
            &[],
        );
        check("fe80::1%eth0", &[], &["fe80::1%eth0"], &[]);
        check("std::vec::Vec abc::def dead::beef a::b", &[], &[], &[]);
        check("12:34:56 y 2026-12-24T12:34:56", &[], &[], &[]);
        // Y otras.
        check(
            "en fe80::1%eth0.100. Y fe80::1.",
            &[],
            &["fe80::1%eth0.100", "fe80::1"],
            &[],
        );
        check("tcp6 0 0 :::22 :::* LISTEN", &[], &[], &[]);
        check("fe80::1g 1:2:3:4:5:6:7:8 ::", &[], &[], &[]);
        check(
            "2001:0db8:85a3:0000:0000:8a2e:0370:7334",
            &[],
            &["2001:0db8:85a3:0000:0000:8a2e:0370:7334"],
            &[],
        );
        check(&"fe80:".repeat(40), &[], &[], &[]);
    }

    #[test]
    fn mac_addresses_and_what_only_looks_like_one() {
        check(
            "link/ether 00:1a:2b:3c:4d:5e brd ff:ff:ff:ff:ff:ff",
            &[],
            &[],
            &["00:1a:2b:3c:4d:5e", "ff:ff:ff:ff:ff:ff"],
        );
        check("00-1A-2B-3C-4D-5E", &[], &[], &["00-1A-2B-3C-4D-5E"]);
        check("001a.2b3c.4d5e  DYNAMIC", &[], &[], &["001a.2b3c.4d5e"]);
        check("001a-2b3c-4d5e", &[], &[], &["001a-2b3c-4d5e"]);
        check(
            "MD5:16:27:ac:a5:76:28:2d:36:63:1b:56:4d:eb:df:a6:48",
            &[],
            &[],
            &[],
        );
        check(
            "16:27:ac:a5:76:28:2d:36:63:1b:56:4d:eb:df:a6:48",
            &[],
            &[],
            &[],
        );
        check("00:11:22:ff:fe:33:44:55", &[], &[], &[]);
        check(
            "infiniband 80:00:00:48:fe:80:00:00:00:00:00:00:00:02:c9:03:00:00:00:01",
            &[],
            &[],
            &[],
        );
        check("123e4567-e89b-12d3-a456-426614174000", &[], &[], &[]);
        check("01:00:1a:2b:3c:4d:5e", &[], &[], &[]);
        check(
            "00:1a:2b:3c:4d:5e: mensaje",
            &[],
            &[],
            &["00:1a:2b:3c:4d:5e"],
        );
        check("00:1a:2b-3c:4d:5e", &[], &[], &[]);
        check(
            "lladdr 52:54:00:12:34:56 REACHABLE",
            &[],
            &[],
            &["52:54:00:12:34:56"],
        );
        // Doce cifras con sus puntos no se distinguen de una de Cisco.
        check("1234.5678.9012", &[], &[], &["1234.5678.9012"]);
        // Y otras.
        check("MAC:00:1a:2b:3c:4d:5e.", &[], &[], &["00:1a:2b:3c:4d:5e"]);
        check(
            "00:1a:2b:3c:4d:5e-00:1a:2b:3c:4d:ff",
            &[],
            &[],
            &["00:1a:2b:3c:4d:5e", "00:1a:2b:3c:4d:ff"],
        );
        check("1234-5678-9012-3456", &[], &[], &[]);
        check("copia-26-12-24-10-21-07.tar", &[], &[], &[]);
        check(
            "fe80::1a:2b:3c:4d:5e:6f",
            &[],
            &["fe80::1a:2b:3c:4d:5e:6f"],
            &[],
        );
        check(
            "2001:db8:1a:2b:3c:4d:5e:6f",
            &[],
            &["2001:db8:1a:2b:3c:4d:5e:6f"],
            &[],
        );
        check("sha256 001a2b3c4d5e 00:1a:2b:3c:4d:5g", &[], &[], &[]);
    }

    /// macOS (y otros BSD) quita el cero de delante de cada grupo.
    #[test]
    fn macs_without_leading_zeros_do_not_bring_false_positives() {
        check("0:1a:2b:3:4d:5e", &[], &[], &["0:1a:2b:3:4d:5e"]);
        check(
            "? (192.168.1.40) at 0:1c:42:0:0:8 on en0 ifscope [ethernet]",
            &["192.168.1.40"],
            &[],
            &["0:1c:42:0:0:8"],
        );
        // Ni listas, ni horas, ni proporciones, ni trozos de algo más largo.
        check("1:2:3:4:5:6", &[], &[], &[]);
        check("0-1c-42-0-0-8 y 1-12-24-10-21-7", &[], &[], &[]);
        check("quedan 1:02:03:04 y 16:9", &[], &[], &[]);
        check("0:1c:42:0:0:8:1 y 7:0:1c:42:0:0:8", &[], &[], &[]);
        check("0:1c:42:0:0", &[], &[], &[]);
        check("a la 1:22:33:4:55:6x", &[], &[], &[]);
    }

    /// Salidas copiadas de las órdenes y los registros de siempre.
    #[test]
    fn real_output_is_understood() {
        // ip a
        check(
            "1: lo: <LOOPBACK,UP,LOWER_UP> mtu 65536 qdisc noqueue",
            &[],
            &[],
            &[],
        );
        check(
            "    link/loopback 00:00:00:00:00:00 brd 00:00:00:00:00:00",
            &[],
            &[],
            &["00:00:00:00:00:00", "00:00:00:00:00:00"],
        );
        check(
            "    inet 127.0.0.1/8 scope host lo",
            &["127.0.0.1/8"],
            &[],
            &[],
        );
        check(
            "    inet6 ::1/128 scope host noprefixroute",
            &[],
            &["::1/128"],
            &[],
        );
        check(
            "    link/ether 02:fc:00:00:00:01 brd ff:ff:ff:ff:ff:ff",
            &[],
            &[],
            &["02:fc:00:00:00:01", "ff:ff:ff:ff:ff:ff"],
        );
        check(
            "       valid_lft forever preferred_lft forever",
            &[],
            &[],
            &[],
        );
        // ip neigh y arp -a (Linux, Windows y macOS)
        check(
            "192.0.2.1 dev eth0 lladdr 02:fc:00:00:00:05 REACHABLE",
            &["192.0.2.1"],
            &[],
            &["02:fc:00:00:00:05"],
        );
        check(
            "_gateway (192.168.1.1) at a4:2b:b0:c1:d2:e3 [ether] on wlp3s0",
            &["192.168.1.1"],
            &[],
            &["a4:2b:b0:c1:d2:e3"],
        );
        check(
            "  192.168.1.1           a4-2b-b0-c1-d2-e3     dinámico",
            &["192.168.1.1"],
            &[],
            &["a4-2b-b0-c1-d2-e3"],
        );
        check(
            "Interfaz: 192.168.1.20 --- 0xb",
            &["192.168.1.20"],
            &[],
            &[],
        );
        check(
            "? (224.0.0.251) at 1:0:5e:0:0:fb on en0 ifscope permanent [ethernet]",
            &["224.0.0.251"],
            &[],
            &["1:0:5e:0:0:fb"],
        );
        // show mac address-table
        check("Vlan    Mac Address       Type        Ports", &[], &[], &[]);
        check(
            " All    0100.0ccc.cccc    STATIC      CPU",
            &[],
            &[],
            &["0100.0ccc.cccc"],
        );
        check(
            "  10    0050.5689.1234    DYNAMIC     Gi1/0/24",
            &[],
            &[],
            &["0050.5689.1234"],
        );
        check("Total Mac Addresses for this criterion: 3", &[], &[], &[]);
        // sshd
        check(
            "Dec 24 10:21:07 web sshd[2211]: Failed password for root from 203.0.113.9 port 40022 ssh2",
            &["203.0.113.9"],
            &[],
            &[],
        );
        check(
            "Dec 24 10:21:08 web sshd[2213]: Accepted publickey for ana from 2001:db8::7 port 51234 \
             ssh2: ED25519 SHA256:1a2B3c4D5e6F7a8B9c0D1e2F3a4B5c6D7e8F9a0B1c2",
            &[],
            &["2001:db8::7"],
            &[],
        );
        check(
            "Dec 24 10:21:09 web sshd[2215]: Connection closed by invalid user admin 203.0.113.9 port 40024 [preauth]",
            &["203.0.113.9"],
            &[],
            &[],
        );
        // iptables: destino, origen y tipo, todo seguido
        check(
            "[UFW BLOCK] IN=eth0 OUT= MAC=52:54:00:12:34:56:aa:bb:cc:dd:ee:ff:08:00 SRC=10.0.0.5 \
             DST=10.0.0.9 LEN=60 TOS=0x00 PREC=0x00 TTL=64 ID=54321 DF PROTO=TCP SPT=51000 DPT=22",
            &["10.0.0.5", "10.0.0.9"],
            &[],
            &["52:54:00:12:34:56", "aa:bb:cc:dd:ee:ff"],
        );
        check("IN=lo OUT= MAC= SRC=127.0.0.1", &["127.0.0.1"], &[], &[]);
        check(
            "MAC=52:54:00:12:34:56:aa:bb:cc:dd:ee:ff:08:00:11",
            &[],
            &[],
            &[],
        );
        // tcpdump pega el puerto con un punto.
        check(
            "10:21:07.123456 IP 192.168.1.10.54321 > 192.168.1.1.53: 12345+ A? ejemplo.com. (29)",
            &["192.168.1.10", "192.168.1.1"],
            &[],
            &[],
        );
        check(
            "10:21:07.123456 IP6 fe80::1.546 > ff02::1:2.547: dhcp6 solicit",
            &[],
            &["fe80::1", "ff02::1:2"],
            &[],
        );
        check(
            "10:21:07.123456 ARP, Request who-has 192.168.1.1 tell 192.168.1.10, length 28",
            &["192.168.1.1", "192.168.1.10"],
            &[],
            &[],
        );
        // ssh-keygen -l y openssl: huellas
        check(
            "2048 MD5:d4:1d:8c:d9:8f:00:b2:04:e9:80:09:98:ec:f8:42:7e ana@web (RSA)",
            &[],
            &[],
            &[],
        );
        check(
            "SHA1 Fingerprint=DA:39:A3:EE:5E:6B:4B:0D:32:55:BF:EF:95:60:18:90:AF:D8:07:09",
            &[],
            &[],
            &[],
        );
    }

    /// Con cualquier cosa: ni falla, ni se sale de la línea, ni se pisa.
    #[test]
    fn any_line_is_safe_and_the_ranges_are_in_order() {
        let pieces: Vec<char> = "0129afAFgz:::...--/%_ =[]>ñÑ漢é🎉MAC".chars().collect();
        let mut seed = 0x2545_f491_u32;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as usize % n
        };
        for _ in 0..4000 {
            let length = next(60);
            let line: Vec<char> = (0..length).map(|_| pieces[next(pieces.len())]).collect();
            for ranges in [ips(&line, Ips::Both), ips(&line, Ips::V4), macs(&line)] {
                let mut end = 0;
                for range in ranges {
                    assert!(end <= range.start && range.start < range.end, "{line:?}");
                    end = range.end;
                }
                assert!(end <= line.len(), "{line:?}");
            }
        }
        for text in [
            "", ":", "::", ".", "/", "%", "1", "fe80::1%", "1.2.3.4/", "MAC=",
        ] {
            found(text);
        }
    }

    /// Líneas pensadas para hacer trabajar de más: el coste no se dispara.
    #[test]
    fn long_hostile_lines_are_quick() {
        let started = std::time::Instant::now();
        for text in [
            "1.", "1:", "a:", ":", "::1 ", "1", "fe80:", "00:", "1.2.3.4.", "1-2-",
        ] {
            let line: Vec<char> = text.chars().cycle().take(30_000).collect();
            ips(&line, Ips::Both);
            macs(&line);
        }
        // (Sin optimizar y con la máquina ocupada; de verdad son milésimas.)
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }
}
