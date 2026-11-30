//! Modo pasivo: adónde abrir el canal de datos según la respuesta a `EPSV`
//! (RFC 2428) o a `PASV` (RFC 959).
//!
//! La dirección que anuncia `PASV` no se usa nunca: el canal de datos se
//! abre siempre con el mismo servidor que el de control, solo en el puerto
//! anunciado. Así un servidor (o quien se haga pasar por él) no puede hacer
//! que GodRemote se conecte a un tercero (el «rebote FTP»), y de paso valen
//! los servidores detrás de NAT que anuncian su dirección interna.

use std::net::Ipv4Addr;

/// Puerto del canal de datos de una respuesta `229 Entering Extended
/// Passive Mode (|||puerto|)`.
pub fn parse_epsv(text: &str) -> Option<u16> {
    let start = text.find('(')?;
    let inside = &text[start + 1..];
    let end = inside.find(')')?;
    let inside = &inside[..end];
    // El delimitador es el primer carácter (normalmente `|`): d d d puerto d.
    let delimiter = inside.chars().next()?;
    if !delimiter.is_ascii_graphic() || delimiter.is_ascii_digit() {
        return None;
    }
    let parts: Vec<&str> = inside.split(delimiter).collect();
    match parts[..] {
        ["", "", "", port, ""] => parse_port(port),
        _ => None,
    }
}

/// Dirección y puerto de una respuesta `227 Entering Passive Mode
/// (h1,h2,h3,h4,p1,p2)`. Hay servidores que no ponen paréntesis: entonces
/// los seis números son los primeros que aparecen.
pub fn parse_pasv(text: &str) -> Option<(Ipv4Addr, u16)> {
    let start = match text.find('(') {
        Some(i) => i + 1,
        None => text.find(|c: char| c.is_ascii_digit())?,
    };
    six_numbers(text[start..].trim_start())
}

/// Seis números del 0 al 255 separados por comas al principio de `text`.
fn six_numbers(text: &str) -> Option<(Ipv4Addr, u16)> {
    let mut numbers = [0u8; 6];
    let mut rest = text;
    for (n, slot) in numbers.iter_mut().enumerate() {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 3 {
            return None;
        }
        *slot = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        if n < 5 {
            rest = rest.strip_prefix(',')?.trim_start();
        }
    }
    // Lo que siga no puede ser otra cifra (sería un séptimo número o uno
    // más largo).
    if rest.starts_with(|c: char| c.is_ascii_digit() || c == ',') {
        return None;
    }
    let ip = Ipv4Addr::new(numbers[0], numbers[1], numbers[2], numbers[3]);
    let port = u16::from(numbers[4]) << 8 | u16::from(numbers[5]);
    (port != 0).then_some((ip, port))
}

fn parse_port(text: &str) -> Option<u16> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u16>().ok().filter(|&port| port != 0)
}

/// Adónde se abre el canal de datos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// El servidor de control (su dirección, o su nombre si se llega a él
    /// por un salto o un proxy).
    pub host: String,
    pub port: u16,
    /// La dirección que anunció `PASV`, si no era la del servidor: no se
    /// usa (véase el comentario del módulo).
    pub ignored: Option<Ipv4Addr>,
}

/// Canal de datos de una respuesta a `EPSV` (`extended`) o a `PASV`.
/// `server` es a quién se abre (el servidor de control) y `server_ip` su
/// dirección, si se sabe.
pub fn target(
    extended: bool,
    text: &str,
    server: &str,
    server_ip: Option<std::net::IpAddr>,
) -> Option<Target> {
    let (port, announced) = if extended {
        (parse_epsv(text)?, None)
    } else {
        let (ip, port) = parse_pasv(text)?;
        (port, Some(ip))
    };
    let ignored = announced.filter(|ip| server_ip != Some(std::net::IpAddr::V4(*ip)));
    Some(Target {
        host: server.to_string(),
        port,
        ignored,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;

    #[test]
    fn epsv_replies() {
        assert_eq!(
            parse_epsv("Entering Extended Passive Mode (|||40123|)"),
            Some(40123)
        );
        // Otro delimitador, el que el servidor elija.
        assert_eq!(parse_epsv("Modo pasivo (!!!2121!)."), Some(2121));
        for bad in [
            "Entering Extended Passive Mode (|||0|)",
            "Entering Extended Passive Mode (|||70000|)",
            "Entering Extended Passive Mode (|1|10.0.0.1|2121|)",
            "Entering Extended Passive Mode (||2121|)",
            "Entering Extended Passive Mode (|||21a|)",
            "Entering Extended Passive Mode |||2121|",
            "(5555|5555|)",
            "",
        ] {
            assert_eq!(parse_epsv(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn pasv_replies() {
        assert_eq!(
            parse_pasv("Entering Passive Mode (127,0,0,1,156,64)."),
            Some((Ipv4Addr::new(127, 0, 0, 1), 156 * 256 + 64))
        );
        // Sin paréntesis y con espacios.
        assert_eq!(
            parse_pasv("=10, 1, 2, 3, 4, 1"),
            Some((Ipv4Addr::new(10, 1, 2, 3), 1025))
        );
        for bad in [
            "Entering Passive Mode (127,0,0,1,0,0)",
            "Entering Passive Mode (256,0,0,1,4,1)",
            "Entering Passive Mode (127,0,0,1,4)",
            "Entering Passive Mode (127,0,0,1,4,1,7)",
            "Entering Passive Mode (1270,0,0,1,4,1)",
            "Entering Passive Mode",
        ] {
            assert_eq!(parse_pasv(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn data_goes_to_the_server_and_never_elsewhere() {
        let server: IpAddr = "192.0.2.10".parse().unwrap();
        // Anuncia su propia dirección: nada que ignorar.
        let same = target(
            false,
            "Entering Passive Mode (192,0,2,10,4,1)",
            "192.0.2.10",
            Some(server),
        )
        .unwrap();
        assert_eq!(
            (same.host.as_str(), same.port, same.ignored),
            ("192.0.2.10", 1025, None)
        );

        // Un tercero (rebote FTP) o una dirección interna detrás de NAT: se
        // conecta al servidor, nunca a la dirección anunciada.
        for (text, announced) in [
            (
                "Entering Passive Mode (198,51,100,7,0,25)",
                [198, 51, 100, 7],
            ),
            ("Entering Passive Mode (10,0,0,9,4,1)", [10, 0, 0, 9]),
            ("Entering Passive Mode (127,0,0,1,0,22)", [127, 0, 0, 1]),
        ] {
            let t = target(false, text, "192.0.2.10", Some(server)).unwrap();
            assert_eq!(t.host, "192.0.2.10");
            assert_eq!(t.ignored, Some(Ipv4Addr::from(announced)));
        }

        // Por un salto se conecta al nombre del servidor.
        let t = target(
            false,
            "Entering Passive Mode (10,0,0,9,4,1)",
            "ftp.interno",
            None,
        )
        .unwrap();
        assert_eq!((t.host.as_str(), t.port), ("ftp.interno", 1025));

        let t = target(true, "Extended (|||5000|)", "192.0.2.10", Some(server)).unwrap();
        assert_eq!((t.port, t.ignored), (5000, None));
        assert!(target(true, "(|||0|)", "x", None).is_none());
    }
}
