//! Los enlaces que salen en los terminales: de quién es una dirección y por
//! dónde hay que abrirla.
//!
//! Lo que un servidor escribe como `http://localhost:3000` es suyo, pero en
//! el navegador de esta máquina `localhost` es esta máquina. Por eso esas
//! direcciones se abren en el navegador tunelizado de ese equipo (véase
//! [`crate::browser`]), donde `localhost` sí es el del servidor, o con el del
//! sistema si ya hay un túnel local que lleve a ese puerto. Lo demás, con el
//! navegador del sistema, como siempre.
//!
//! Aquí solo se decide, sin abrir nada: quien lo abre es la interfaz (véase
//! `ui::links_view`).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::model::{Tunnel, TunnelKind};

/// Por dónde se abre una dirección.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// Con el navegador del sistema, tal como está escrita.
    System,
    /// Con el navegador del sistema y esta dirección, que pasa por un túnel
    /// local ya abierto hacia ese puerto del servidor.
    Tunnel(String),
    /// Con el navegador tunelizado del equipo y esta dirección.
    Server(String),
}

/// Las partes de una dirección que hacen falta para decidir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Address<'a> {
    scheme: &'a str,
    /// `usuario:clave`, si lo lleva delante del equipo.
    user: Option<&'a str>,
    /// Con sus corchetes, si es una dirección IPv6.
    host: &'a str,
    port: Option<u16>,
    /// Desde la primera `/`, `?` o `#`.
    rest: &'a str,
}

impl<'a> Address<'a> {
    fn parse(url: &'a str) -> Option<Self> {
        let (scheme, after) = url.split_once("://")?;
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let (authority, rest) = after.split_at(end);
        let (user, place) = match authority.rsplit_once('@') {
            Some((user, place)) => (Some(user), place),
            None => (None, authority),
        };
        let (host, port) = if place.starts_with('[') {
            let (host, tail) = place.split_at(place.find(']')? + 1);
            match tail.strip_prefix(':') {
                Some(port) => (host, port),
                None if tail.is_empty() => (host, ""),
                None => return None,
            }
        } else {
            place.split_once(':').unwrap_or((place, ""))
        };
        if host.is_empty() {
            return None;
        }
        let port = match port {
            "" => None,
            port => Some(port.parse().ok()?),
        };
        Some(Self {
            scheme,
            user,
            host,
            port,
            rest,
        })
    }

    /// Es de las que abre el navegador tunelizado (los de ahora ya no
    /// entienden `ftp://`).
    fn is_web(&self) -> bool {
        self.default_port().is_some()
    }

    fn default_port(&self) -> Option<u16> {
        if self.scheme.eq_ignore_ascii_case("http") {
            Some(80)
        } else if self.scheme.eq_ignore_ascii_case("https") {
            Some(443)
        } else {
            None
        }
    }

    /// La misma dirección con otro equipo y otro puerto.
    fn at(&self, host: &str, port: Option<u16>) -> String {
        let user = self.user.map(|u| format!("{u}@")).unwrap_or_default();
        let port = port
            .filter(|port| Some(*port) != self.default_port())
            .map(|port| format!(":{port}"))
            .unwrap_or_default();
        format!("{}://{user}{host}{port}{}", self.scheme, self.rest)
    }
}

/// La IP que es ese nombre de equipo, si es una IP (`[::ffff:127.0.0.1]`
/// cuenta como `127.0.0.1`).
fn ip_of(host: &str) -> Option<IpAddr> {
    let bare = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    bare.parse::<IpAddr>().ok().map(|ip| ip.to_canonical())
}

/// `localhost` o un nombre de los suyos (`app.localhost`).
fn is_localhost(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "localhost" || host.ends_with(".localhost")
}

/// Ese nombre es siempre la máquina que lo escribe: `localhost`, `127.x.x.x`,
/// `[::1]` o el «todas mis direcciones» con el que se presentan muchos
/// servidores (`0.0.0.0` y `[::]`).
fn is_own_host(host: &str) -> bool {
    is_localhost(host) || ip_of(host).is_some_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

/// La dirección es de la propia máquina que la escribe (véase
/// [`is_own_host`]) y se puede abrir en un navegador.
pub fn is_own(url: &str) -> bool {
    Address::parse(url).is_some_and(|address| address.is_web() && is_own_host(address.host))
}

/// Una página web (`http` o `https`), que es lo que abre el navegador
/// tunelizado.
pub fn is_web(url: &str) -> bool {
    Address::parse(url).is_some_and(|address| address.is_web())
}

/// La dirección lleva un usuario delante del equipo
/// (`https://banco.es@otro.com`): a primera vista parece llevar a otro sitio.
pub fn carries_user(url: &str) -> bool {
    url.split_once("://")
        .and_then(|(_, after)| after.split(['/', '?', '#']).next())
        .is_some_and(|authority| authority.contains('@'))
}

const LOOPBACK: &str = "127.0.0.1";

/// Una de las `127.x.x.x` que no es la de siempre: ahí `localhost` no llega.
fn particular(host: &str) -> Option<IpAddr> {
    const USUAL: [IpAddr; 2] = [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
    ];
    ip_of(host).filter(|ip| ip.is_loopback() && !USUAL.contains(ip))
}

/// El túnel acaba en ese puerto del servidor.
fn leads_to(tunnel: &Tunnel, address: &Address<'_>) -> bool {
    let target = tunnel.target_host.trim();
    tunnel.kind == TunnelKind::Local
        && Some(tunnel.target_port) == address.port.or(address.default_port())
        && is_own_host(target)
        && particular(target) == particular(address.host)
}

/// La misma dirección, entrando por donde escucha ese túnel en esta máquina.
/// `localhost` y los suyos conservan el nombre si se puede (hay servidores
/// que contestan una cosa u otra según el nombre); las demás van a la
/// dirección en la que escucha.
fn through(address: &Address<'_>, tunnel: &Tunnel) -> String {
    let listen = tunnel.listen_host.trim();
    let own = is_own_host(listen) && particular(listen).is_none();
    let host = match ip_of(listen) {
        _ if own && is_localhost(address.host) => address.host.to_string(),
        Some(IpAddr::V4(_)) if own => LOOPBACK.to_string(),
        Some(IpAddr::V6(_)) if own => "[::1]".to_string(),
        Some(IpAddr::V6(ip)) => format!("[{ip}]"),
        _ => listen.to_string(),
    };
    address.at(&host, Some(tunnel.listen_port))
}

/// Por dónde se abre `url`, pulsada en un terminal. `ssh`: el terminal es de
/// un equipo SSH y está conectado; `tunnels`: los túneles de ese equipo que
/// están activos.
pub fn route<'a>(url: &str, ssh: bool, tunnels: impl IntoIterator<Item = &'a Tunnel>) -> Route {
    let own = |address: &Address<'_>| ssh && address.is_web() && is_own_host(address.host);
    let Some(address) = Address::parse(url).filter(own) else {
        return Route::System;
    };
    if let Some(tunnel) = tunnels
        .into_iter()
        .find(|tunnel| leads_to(tunnel, &address))
    {
        return Route::Tunnel(through(&address, tunnel));
    }
    // «Todas mis direcciones» no es un sitio al que conectar: es su
    // `localhost`.
    let everywhere = ip_of(address.host).is_some_and(|ip| ip.is_unspecified());
    Route::Server(if everywhere {
        address.at("localhost", address.port)
    } else {
        url.to_string()
    })
}

/// La dirección de un puerto que un contenedor publica en su equipo, tal
/// como lo escriben Docker y Podman: `0.0.0.0:8080->80/tcp` es
/// `http://localhost:8080`. `None` si no está publicado, es un rango o no es
/// TCP.
pub fn published(port: &str) -> Option<String> {
    let (outside, inside) = port.split_once("->")?;
    let inside = inside.strip_suffix("/tcp")?;
    let (host, port) = outside.rsplit_once(':')?;
    let port = port.parse::<u16>().ok().filter(|port| *port > 0)?;
    let scheme = if inside == "443" { "https" } else { "http" };
    // (Una IPv6 puede venir sin corchetes: `:::8080->80/tcp`.)
    Some(match ip_of(host)? {
        ip if ip.is_unspecified() => format!("{scheme}://localhost:{port}"),
        IpAddr::V6(ip) => format!("{scheme}://[{ip}]:{port}"),
        IpAddr::V4(ip) => format!("{scheme}://{ip}:{port}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(listen: (&str, u16), target: (&str, u16)) -> Tunnel {
        Tunnel {
            kind: TunnelKind::Local,
            listen_host: listen.0.into(),
            listen_port: listen.1,
            target_host: target.0.into(),
            target_port: target.1,
        }
    }

    fn server(url: &str) -> Route {
        Route::Server(url.into())
    }

    /// Cada forma de decir «esta misma máquina» sale por el servidor que la
    /// ha escrito.
    #[test]
    fn what_belongs_to_the_server_goes_through_it() {
        for url in [
            "http://localhost:3000",
            "http://localhost:3000/ruta?a=1&b=2#parte",
            "https://localhost",
            "HTTP://LocalHost:3000/",
            "http://localhost.:3000/",
            "http://app.localhost:5173/",
            "http://127.0.0.1:8080/",
            "http://127.0.1.1/",
            "http://127.9.8.7:1/",
            "http://[::1]:3000/",
            "https://[::1]",
            "http://[::ffff:127.0.0.1]:3000/",
            "http://ana@localhost:3000/",
        ] {
            assert!(is_own(url), "{url}");
            assert_eq!(route(url, true, []), server(url), "{url}");
        }
        // «Todas mis direcciones» se pide como localhost, con su puerto y su
        // ruta.
        for (url, asked) in [
            ("http://0.0.0.0:8000/", "http://localhost:8000/"),
            ("http://0.0.0.0", "http://localhost"),
            ("https://0.0.0.0:443/a?b=1#c", "https://localhost/a?b=1#c"),
            ("http://[::]:8000/x", "http://localhost:8000/x"),
        ] {
            assert!(is_own(url), "{url}");
            assert_eq!(route(url, true, []), server(asked), "{url}");
        }
    }

    #[test]
    fn the_rest_goes_to_the_system_browser() {
        for url in [
            "https://ejemplo.com/",
            "http://10.0.0.5:3000/",
            "http://192.168.1.1",
            "http://localhost.ejemplo.com:3000/",
            "http://milocalhost/",
            "http://ejemplo.com/?u=http://localhost:3000",
            "http://localhost@ejemplo.com/",
            "http://128.0.0.1/",
            "http://[fe80::1]/",
            // El navegador tunelizado no entiende ftp.
            "ftp://localhost/pub",
            // Un puerto que no lo es: que lo diga el navegador.
            "http://localhost:99999/",
            "http://localhost:3000x/",
            "http://",
            "no es una dirección",
        ] {
            assert!(!is_own(url), "{url}");
            assert_eq!(route(url, true, []), Route::System, "{url}");
        }
    }

    /// En un terminal local, por el puerto serie, por Telnet o de un equipo
    /// SSH desconectado: siempre el navegador del sistema y la dirección tal
    /// cual, aunque sea localhost.
    #[test]
    fn without_a_connection_nothing_goes_through_a_server() {
        let tunnel = local((LOOPBACK, 9000), ("localhost", 3000));
        for url in [
            "http://localhost:3000",
            "http://0.0.0.0:3000/",
            "https://ejemplo.com",
        ] {
            assert_eq!(route(url, false, [&tunnel]), Route::System);
        }
    }

    /// Por un servidor se puede abrir cualquier página web, pero nada más.
    #[test]
    fn only_web_pages_can_go_through_a_server() {
        for url in ["https://ejemplo.com/a?b", "HTTP://10.0.0.5:3000/"] {
            assert!(is_web(url), "{url}");
        }
        for url in ["ftp://ejemplo.com/", "http://", "ejemplo.com"] {
            assert!(!is_web(url), "{url}");
        }
    }

    /// Con un túnel local activo hacia ese puerto basta el navegador del
    /// sistema, entrando por donde escucha.
    #[test]
    fn an_active_tunnel_is_enough() {
        let by = |url: &str, tunnel: &Tunnel| route(url, true, [tunnel]);
        let tunnel = |url: &str| Route::Tunnel(url.into());

        // El mismo puerto a los dos lados: la dirección no cambia.
        let same = local((LOOPBACK, 3000), ("localhost", 3000));
        for url in [
            "http://localhost:3000",
            "http://app.localhost:3000/x",
            "http://127.0.0.1:3000/x?y#z",
        ] {
            assert_eq!(by(url, &same), tunnel(url));
        }
        // Otro puerto de este lado.
        let other = local((LOOPBACK, 13000), (LOOPBACK, 3000));
        assert_eq!(
            by("http://localhost:3000/x", &other),
            tunnel("http://localhost:13000/x")
        );
        assert_eq!(
            by("http://0.0.0.0:3000/", &other),
            tunnel("http://127.0.0.1:13000/")
        );
        assert_eq!(
            by("http://[::1]:3000/", &other),
            tunnel("http://127.0.0.1:13000/")
        );
        // Los puertos de fábrica también cuentan.
        let secure = local(("localhost", 8443), ("::1", 443));
        assert_eq!(
            by("https://localhost/a", &secure),
            tunnel("https://localhost:8443/a")
        );
        assert_eq!(
            by("https://127.0.0.1/a", &secure),
            tunnel("https://localhost:8443/a")
        );
        // Escuchando en todas partes, en IPv6 o en otra dirección.
        for (listen, url) in [
            ("0.0.0.0", "http://127.0.0.1:9000/"),
            ("::1", "http://[::1]:9000/"),
            ("::", "http://[::1]:9000/"),
            ("127.0.0.2", "http://127.0.0.2:9000/"),
            ("192.168.1.10", "http://192.168.1.10:9000/"),
            ("fd00::1", "http://[fd00::1]:9000/"),
        ] {
            let by_ip = local((listen, 9000), (LOOPBACK, 3000));
            assert_eq!(
                by("http://127.0.0.1:3000/", &by_ip),
                tunnel(url),
                "{listen}"
            );
        }
        // Y donde `localhost` no llega, el nombre no vale.
        let lan = local(("192.168.1.10", 3000), (LOOPBACK, 3000));
        assert_eq!(
            by("http://localhost:3000/", &lan),
            tunnel("http://192.168.1.10:3000/")
        );
    }

    #[test]
    fn other_tunnels_do_not_count() {
        let url = "http://localhost:3000/";
        let dynamic = Tunnel {
            kind: TunnelKind::Dynamic,
            ..local((LOOPBACK, 1080), (LOOPBACK, 3000))
        };
        let remote = Tunnel {
            kind: TunnelKind::Remote,
            ..local((LOOPBACK, 3000), (LOOPBACK, 3000))
        };
        for tunnel in [
            &dynamic,
            &remote,
            // A otro puerto y a otra máquina.
            &local((LOOPBACK, 3000), (LOOPBACK, 3001)),
            &local((LOOPBACK, 3000), ("10.0.0.5", 3000)),
            // A otra de las 127.x.x.x, que es otro sitio.
            &local((LOOPBACK, 3000), ("127.0.0.53", 3000)),
        ] {
            assert_eq!(route(url, true, [tunnel]), server(url), "{tunnel:?}");
        }
        let resolver = local((LOOPBACK, 5353), ("127.0.0.53", 80));
        assert_eq!(
            route("http://127.0.0.53/", true, [&resolver]),
            Route::Tunnel("http://127.0.0.1:5353/".into())
        );
        // Entre varios, el que lleva ahí.
        let wanted = local((LOOPBACK, 4000), (LOOPBACK, 3000));
        assert_eq!(
            route(url, true, [&dynamic, &resolver, &wanted]),
            Route::Tunnel("http://localhost:4000/".into())
        );
    }

    #[test]
    fn the_published_ports_of_a_container_have_an_address() {
        for (port, url) in [
            ("0.0.0.0:8080->80/tcp", "http://localhost:8080"),
            ("[::]:8080->80/tcp", "http://localhost:8080"),
            (":::8080->80/tcp", "http://localhost:8080"),
            ("127.0.0.1:18080->8080/tcp", "http://127.0.0.1:18080"),
            ("0.0.0.0:8443->443/tcp", "https://localhost:8443"),
            ("10.0.0.5:3000->3000/tcp", "http://10.0.0.5:3000"),
            ("[fd00::5]:3000->3000/tcp", "http://[fd00::5]:3000"),
        ] {
            assert_eq!(published(port).as_deref(), Some(url), "{port}");
        }
        for port in [
            "80/tcp",
            "0.0.0.0:53->53/udp",
            "0.0.0.0:8000-8010->8000-8010/tcp",
            "0.0.0.0:0->80/tcp",
            "",
            "…",
        ] {
            assert_eq!(published(port), None, "{port}");
        }
    }

    #[test]
    fn a_user_before_the_host_is_noticed() {
        for url in [
            "https://banco.es@otro.com/",
            "https://banco.es:443@otro.com",
            "http://@ejemplo.com/",
        ] {
            assert!(carries_user(url), "{url}");
        }
        for url in [
            "https://banco.es/@ana",
            "https://banco.es?a=b@c",
            "https://banco.es/#a@b",
            "https://banco.es",
            "sin esquema@nada",
        ] {
            assert!(!carries_user(url), "{url}");
        }
    }
}
