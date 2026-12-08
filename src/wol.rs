//! Wake-on-LAN: encender un equipo apagado mandándole el «paquete mágico».
//!
//! El paquete son 6 bytes `0xFF` seguidos de la dirección MAC repetida 16
//! veces, en un datagrama UDP que se manda a la difusión de la red local (el
//! equipo está apagado: no tiene dirección IP, y es su tarjeta de red la que
//! escucha). **No hay respuesta**: que el paquete salga no quiere decir que
//! el equipo arranque, así que lo único que se puede afirmar es que se ha
//! enviado. Para saber si ha arrancado, [`wait_until_up`] prueba cada poco
//! el puerto de su protocolo.
//!
//! El destino solo puede ser una dirección de difusión o de la red local
//! (véase [`Target::parse`]): un paquete a una dirección cualquiera de
//! Internet no encendería nada y sería tráfico no pedido hacia un tercero.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};

use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::trf;

/// Puerto de fábrica: el 9 (`discard`), el más habitual.
pub const DEFAULT_PORT: u16 = 9;

/// Destino de fábrica: la difusión general de la red local.
pub const DEFAULT_BROADCAST: &str = "255.255.255.255";

/// Largo del paquete mágico: 6 bytes de sincronización y 16 copias de la MAC.
pub const PACKET_LEN: usize = 6 + 16 * 6;

/// Wake-on-LAN de un equipo: su dirección MAC y, si hace falta, a dónde
/// mandar el paquete.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wol {
    /// Dirección MAC de la tarjeta de red que ha de despertar. Vacía: no se
    /// puede encender.
    #[serde(rename = "mac")]
    pub mac: String,
    /// Dirección a la que se manda el paquete. Vacía: la de fábrica
    /// ([`DEFAULT_BROADCAST`]).
    #[serde(rename = "difusion", skip_serializing_if = "String::is_empty")]
    pub broadcast: String,
    /// Puerto UDP de destino (0: el de fábrica, [`DEFAULT_PORT`]).
    #[serde(rename = "puerto", skip_serializing_if = "is_zero")]
    pub port: u16,
}

fn is_zero(port: &u16) -> bool {
    *port == 0
}

impl Wol {
    /// `true` si no dice nada (no hace falta guardarlo).
    pub fn is_empty(&self) -> bool {
        self.mac.trim().is_empty() && self.broadcast.trim().is_empty() && self.port == 0
    }

    /// El destino tal como se va a usar, con los valores de fábrica puestos.
    pub fn target(&self) -> String {
        let host = match self.broadcast.trim() {
            "" => DEFAULT_BROADCAST,
            other => other,
        };
        format!("{host}:{}", self.effective_port())
    }

    pub fn effective_port(&self) -> u16 {
        match self.port {
            0 => DEFAULT_PORT,
            port => port,
        }
    }

    /// Recorta y normaliza lo escrito (la MAC, en minúsculas con «:»).
    pub fn clean(&mut self) {
        self.broadcast = self.broadcast.trim().to_string();
        if let Ok(mac) = parse_mac(&self.mac) {
            self.mac = format_mac(&mac);
        } else {
            self.mac = self.mac.trim().to_string();
        }
    }

    /// Comprueba lo que se ha escrito. `Ok(())` también si está todo vacío
    /// (es opcional).
    pub fn validate(&self) -> Result<(), String> {
        if self.mac.trim().is_empty() {
            if !self.broadcast.trim().is_empty() {
                return Err(tr("Wake-on-LAN: indica la dirección MAC").into());
            }
            return Ok(());
        }
        parse_mac(&self.mac)?;
        Target::parse(&self.broadcast, self.effective_port()).map(|_| ())
    }
}

/// Lee una dirección MAC escrita con «:», con «-» o sin separadores.
pub fn parse_mac(text: &str) -> Result<[u8; 6], String> {
    let text = text.trim();
    let bad = || -> String {
        tr("La dirección MAC no es válida: son seis bytes en hexadecimal, como 00:11:22:33:44:55")
            .into()
    };
    let digits: String = if text.contains(':') || text.contains('-') {
        let parts: Vec<&str> = text.split([':', '-']).collect();
        if parts.len() != 6 || parts.iter().any(|p| p.len() != 2) {
            return Err(bad());
        }
        parts.concat()
    } else {
        text.to_string()
    };
    if digits.len() != 12 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(bad());
    }
    let mut mac = [0u8; 6];
    for (i, byte) in mac.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digits[i * 2..i * 2 + 2], 16).map_err(|_| bad())?;
    }
    // La de difusión (todo unos) y la nula no son de ninguna tarjeta.
    if mac == [0xFF; 6] || mac == [0; 6] {
        return Err(tr("Esa dirección MAC no es de ningún equipo").into());
    }
    Ok(mac)
}

/// La MAC en minúsculas y con «:», como se guarda y se enseña.
pub fn format_mac(mac: &[u8; 6]) -> String {
    mac.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// El paquete mágico de una MAC.
pub fn magic_packet(mac: &[u8; 6]) -> [u8; PACKET_LEN] {
    let mut packet = [0xFFu8; PACKET_LEN];
    for copy in 0..16 {
        let at = 6 + copy * 6;
        packet[at..at + 6].copy_from_slice(mac);
    }
    packet
}

/// Destino comprobado al que se puede mandar un paquete mágico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub addr: SocketAddr,
    /// Es una dirección de difusión (hay que pedir permiso al socket).
    pub broadcast: bool,
    /// Lo escrito, para los mensajes.
    pub written: String,
}

/// `true` si la dirección es de una red local (privada, enlace local o la
/// propia máquina) y no de Internet.
fn is_local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || ip.is_loopback()
}

impl Target {
    /// Comprueba a dónde se mandaría el paquete. `written` vacío: la
    /// difusión de fábrica.
    pub fn parse(written: &str, port: u16) -> Result<Self, String> {
        let written = written.trim();
        let host = if written.is_empty() {
            DEFAULT_BROADCAST
        } else {
            written
        };
        if port == 0 {
            return Err(tr("Wake-on-LAN: el puerto no es válido").into());
        }
        // Se admite un nombre, pero tiene que resolver a una dirección que
        // valga (la de difusión de la red suele tenerlo).
        let addrs: Vec<SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|_| {
                trf!(
                    "No se sabe a qué dirección corresponde «{host}»",
                    host = host.to_string()
                )
            })?
            .collect();
        let Some(addr) = addrs
            .iter()
            .find(|addr| matches!(addr.ip(), IpAddr::V4(_)))
            .copied()
        else {
            return Err(tr(
                "El paquete de Wake-on-LAN solo viaja por IPv4: indica una dirección IPv4 de \
                 difusión",
            )
            .into());
        };
        let IpAddr::V4(ip) = addr.ip() else {
            unreachable!("se ha filtrado por IPv4")
        };
        let broadcast = ip.is_broadcast() || ip.octets()[3] == 255;
        if !broadcast && !is_local(ip) {
            return Err(trf!(
                "«{host}» no es una dirección de difusión ni de la red local: a una dirección de \
                 Internet no se manda nada",
                host = host.to_string()
            ));
        }
        Ok(Self {
            addr,
            broadcast,
            written: host.to_string(),
        })
    }
}

/// Manda el paquete mágico. Devuelve a dónde se ha mandado, para contarlo.
/// Que no falle **no** quiere decir que el equipo se encienda.
pub fn send(wol: &Wol) -> Result<Target, String> {
    let mac = parse_mac(&wol.mac)?;
    let target = Target::parse(&wol.broadcast, wol.effective_port())?;
    send_to(&mac, &target)?;
    Ok(target)
}

/// Manda el paquete mágico a un destino ya comprobado.
pub fn send_to(mac: &[u8; 6], target: &Target) -> Result<(), String> {
    let socket = UdpSocket::bind(("0.0.0.0", 0))
        .map_err(|e| trf!("No se pudo abrir el socket UDP: {e}", e = e.to_string()))?;
    if target.broadcast {
        socket.set_broadcast(true).map_err(|e| {
            trf!(
                "Esta máquina no deja mandar a la difusión: {e}",
                e = e.to_string()
            )
        })?;
    }
    let packet = magic_packet(mac);
    let sent = socket
        .send_to(&packet, target.addr)
        .map_err(|e| trf!("No se pudo enviar el paquete: {e}", e = e.to_string()))?;
    if sent != packet.len() {
        return Err(tr("El paquete se ha enviado a medias").into());
    }
    Ok(())
}

/// Prueba cada `every` si `host:port` acepta conexiones, hasta `timeout`.
/// `true` si ha contestado (el equipo ya está en pie).
pub async fn wait_until_up(
    host: &str,
    port: u16,
    every: std::time::Duration,
    timeout: std::time::Duration,
) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let attempt = tokio::time::timeout(
            every.min(std::time::Duration::from_secs(5)),
            tokio::net::TcpStream::connect((host, port)),
        )
        .await;
        if matches!(attempt, Ok(Ok(_))) {
            return true;
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return false;
        }
        tokio::time::sleep_until((now + every).min(deadline)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_addresses_are_read_in_the_three_ways() {
        let expected = [0x00, 0x11, 0x22, 0xaa, 0xbb, 0xcc];
        for text in [
            "00:11:22:aa:bb:cc",
            "00-11-22-AA-BB-CC",
            "001122AABBCC",
            "  00:11:22:AA:BB:CC  ",
        ] {
            assert_eq!(parse_mac(text).unwrap(), expected, "{text}");
        }
        assert_eq!(format_mac(&expected), "00:11:22:aa:bb:cc");
    }

    #[test]
    fn bad_mac_addresses_are_refused() {
        for text in [
            "",
            "00:11:22:aa:bb",
            "00:11:22:aa:bb:cc:dd",
            "00:11:22:aa:bb:gg",
            "0:11:22:aa:bb:cc",
            "001122aabbc",
            "001122aabbccdd",
            "00:11-22:aa:bb:cc:",
            "ff:ff:ff:ff:ff:ff",
            "00:00:00:00:00:00",
            "la de mi portátil",
        ] {
            assert!(parse_mac(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn the_magic_packet_is_six_ff_and_sixteen_macs() {
        let mac = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06];
        let packet = magic_packet(&mac);
        assert_eq!(packet.len(), 102);
        assert_eq!(&packet[..6], &[0xFF; 6]);
        for copy in 0..16 {
            let at = 6 + copy * 6;
            assert_eq!(&packet[at..at + 6], &mac, "copia {copy}");
        }
    }

    #[test]
    fn only_broadcast_or_local_addresses_are_accepted() {
        // De fábrica, la difusión general.
        let target = Target::parse("", DEFAULT_PORT).unwrap();
        assert_eq!(target.addr, "255.255.255.255:9".parse().unwrap());
        assert!(target.broadcast);
        // Difusión de una red concreta, y direcciones de red local.
        for host in ["192.168.1.255", "10.0.0.255"] {
            let target = Target::parse(host, 9).unwrap();
            assert!(target.broadcast, "{host}");
        }
        for host in ["192.168.1.10", "10.3.4.5", "172.16.0.1", "169.254.1.1"] {
            let target = Target::parse(host, 7).unwrap();
            assert!(!target.broadcast, "{host}");
            assert_eq!(target.addr.port(), 7);
        }
        // Internet, no.
        for host in ["8.8.8.8", "203.0.113.4", "1.2.3.4"] {
            let e = Target::parse(host, 9).unwrap_err();
            assert!(e.contains("red local"), "{host}: {e}");
        }
        // Puerto cero y nombres que no resuelven.
        assert!(Target::parse("", 0).is_err());
        assert!(Target::parse("no-existe.invalid", 9).is_err());
        // IPv6 no sirve para el paquete mágico.
        assert!(Target::parse("[::1]", 9).is_err());
    }

    #[test]
    fn the_packet_arrives_at_the_destination() {
        // Sin difusión (que la máquina de las pruebas puede no dejar): a la
        // propia máquina, que también es «red local».
        let listener = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let wol = Wol {
            mac: "00:11:22:33:44:55".into(),
            broadcast: "127.0.0.1".into(),
            port,
        };
        assert_eq!(wol.validate(), Ok(()));
        assert_eq!(wol.target(), format!("127.0.0.1:{port}"));
        let target = send(&wol).unwrap();
        assert_eq!(target.addr.port(), port);
        let mut buffer = [0u8; 256];
        let (len, _) = listener.recv_from(&mut buffer).unwrap();
        assert_eq!(len, PACKET_LEN);
        assert_eq!(
            &buffer[..len],
            &magic_packet(&[0x00, 0x11, 0x22, 0x33, 0x44, 0x55])
        );
    }

    #[test]
    fn what_is_written_is_checked_before_sending() {
        // Vacío: es opcional, no estorba.
        let mut wol = Wol::default();
        assert!(wol.is_empty() && wol.validate().is_ok());
        assert!(send(&wol).is_err());
        // Un destino sin MAC no vale para nada.
        wol.broadcast = "192.168.1.255".into();
        assert!(wol.validate().is_err());
        // Con MAC, los valores de fábrica.
        let mut wol = Wol {
            mac: "0:1:2:3:4:5".into(),
            ..Default::default()
        };
        assert!(wol.validate().is_err());
        wol.mac = " 00-11-22-33-44-55 ".into();
        wol.clean();
        assert_eq!(wol.mac, "00:11:22:33:44:55");
        assert_eq!(wol.effective_port(), DEFAULT_PORT);
        assert_eq!(wol.target(), "255.255.255.255:9");
        assert!(wol.validate().is_ok() && !wol.is_empty());
        // Y un destino de Internet se rechaza antes de mandar nada.
        wol.broadcast = "8.8.8.8".into();
        assert!(wol.validate().is_err() && send(&wol).is_err());
    }
}
