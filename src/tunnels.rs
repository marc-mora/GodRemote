//! Túneles SSH: reenvío local (`-L`), remoto (`-R`) y dinámico SOCKS5 (`-D`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::{Result, bail};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::model::{Tunnel, TunnelKind};
use crate::ssh::{SshConnection, SshHandle};
use crate::trf;

/// Lo que se espera a que el servidor deje de escuchar en los puertos de los
/// remotos que ya no quiere nadie.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
pub enum TunnelStatus {
    Active,
    Failed(String),
}

/// Los puertos en los que se le ha pedido al servidor que escuche para esta
/// conexión.
pub type RemoteForwards = Mutex<HashMap<u32, RemoteForward>>;

/// Uno de ellos.
#[derive(Default)]
pub struct RemoteForward {
    /// Las direcciones en las que se le ha pedido.
    hosts: Vec<String>,
    /// Adónde se lleva lo que entre. Sin destino no se deja entrar nada: ya no
    /// lo quiere nadie, aunque el servidor siga escuchando.
    pub target: Option<(String, u16)>,
}

/// Función que informa del estado del túnel número `index`.
pub type Report = Arc<dyn Fn(usize, TunnelStatus) + Send + Sync>;

/// Túneles en marcha; al soltarlo dejan de aceptarse conexiones, también las
/// que lleguen por el servidor aunque la conexión SSH siga con otras cosas.
#[derive(Default)]
pub struct TunnelSet {
    tasks: Vec<JoinHandle<()>>,
    /// Cómo ha quedado cada uno.
    statuses: Vec<(Tunnel, TunnelStatus)>,
    /// Los puertos del servidor de los remotos, y la conexión a la que se le
    /// pidieron.
    remote: Vec<u32>,
    connection: Weak<SshConnection>,
}

impl Drop for TunnelSet {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        if self.remote.is_empty() {
            return;
        }
        let Some(handle) = self.connection.upgrade() else {
            return;
        };
        // Desde ya, y aunque el servidor tarde en enterarse o no sepa dejar de
        // escuchar.
        if let Ok(mut forwards) = handle.shared.remote_forwards.lock() {
            for port in &self.remote {
                if let Some(forward) = forwards.get_mut(port) {
                    forward.target = None;
                }
            }
        }
        // (Si la conexión se cierra con ellos, no hay nada que pedirle.)
        let connection = self.connection.clone();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Some(handle) = connection.upgrade() {
                    let _turn = handle.shared.tunnels.0.lock().await;
                    stop_listening(&handle).await;
                }
            });
        }
    }
}

/// Le pide al servidor que deje de escuchar en los puertos que ya no quiere
/// nadie. Se hace con el turno de [`Carried`], para no cruzarse con quien los
/// vuelva a pedir.
async fn stop_listening(handle: &SshHandle) {
    let unwanted: Vec<(u32, String)> = {
        let forwards = handle.shared.remote_forwards.lock().unwrap();
        let unwanted = forwards.iter().filter(|(_, f)| f.target.is_none());
        unwanted
            .flat_map(|(port, f)| f.hosts.iter().map(|host| (*port, host.clone())))
            .collect()
    };
    for (port, host) in unwanted {
        let asked = handle.cancel_tcpip_forward(host.as_str(), port);
        // (Hay servidores que no saben: ese sigue escuchando hasta que se
        // corte la conexión, y se recuerda para cuando alguien lo pida.)
        if let Ok(Ok(())) = tokio::time::timeout(STOP_TIMEOUT, asked).await {
            forget(handle, port, &host);
        }
    }
}

/// El servidor no escucha ahí para esta conexión.
fn forget(handle: &SshHandle, port: u32, host: &str) {
    let mut forwards = handle.shared.remote_forwards.lock().unwrap();
    if let Some(forward) = forwards.get_mut(&port) {
        forward.hosts.retain(|known| known != host);
        if forward.hosts.is_empty() {
            forwards.remove(&port);
        }
    }
}

/// Los túneles del equipo que lleva una conexión. Son de la conexión, no de
/// una consola: los abre la primera y siguen mientras quede alguna de las
/// que van por ella (véase `crate::console`).
#[derive(Default)]
pub struct Carried(tokio::sync::Mutex<Weak<TunnelSet>>);

/// Los túneles con los que se queda una consola.
pub(crate) struct Kept {
    /// Mientras se conserve, siguen en marcha.
    _set: Arc<TunnelSet>,
    /// Ya los llevaba la conexión: cuáles son y cómo están. (Pueden no ser los
    /// que pide la consola: la ficha ha podido cambiar desde que se abrieron.)
    pub running: Option<Vec<(Tunnel, TunnelStatus)>>,
}

impl Carried {
    /// Se queda con los que ya lleva la conexión o, si no lleva ninguno, los
    /// pone en marcha (y entonces cuenta cómo ha ido con `report`). Dos
    /// consolas que lleguen a la vez no los abren dos veces: la segunda
    /// espera.
    pub(crate) async fn keep(
        &self,
        handle: &SshHandle,
        tunnels: &[Tunnel],
        report: Report,
    ) -> Kept {
        let mut current = self.0.lock().await;
        if let Some(set) = current.upgrade() {
            let running = Some(set.statuses.clone());
            return Kept { _set: set, running };
        }
        stop_listening(handle).await;
        let set = Arc::new(start(handle, tunnels, report).await);
        *current = Arc::downgrade(&set);
        Kept {
            _set: set,
            running: None,
        }
    }
}

/// Pone en marcha los túneles de una sesión sobre una conexión ya abierta.
pub async fn start(handle: &SshHandle, tunnels: &[Tunnel], report: Report) -> TunnelSet {
    let mut set = TunnelSet::default();
    set.connection = Arc::downgrade(handle);
    for (index, tunnel) in tunnels.iter().enumerate() {
        let result = match tunnel.kind {
            TunnelKind::Local | TunnelKind::Dynamic => listen(handle.clone(), tunnel.clone()).await,
            TunnelKind::Remote => {
                set.remote.push(tunnel.listen_port as u32);
                remote(handle, tunnel).await.map(|()| None)
            }
        };
        let status = match result {
            Ok(task) => {
                set.tasks.extend(task);
                TunnelStatus::Active
            }
            Err(e) => TunnelStatus::Failed(format!("{e:#}")),
        };
        set.statuses.push((tunnel.clone(), status.clone()));
        report(index, status);
    }
    set
}

/// Pide al servidor que escuche. Si ya lo hacía de antes para esta conexión
/// (no ha sabido dejarlo), que diga que no es lo normal, y no un fallo.
async fn remote(handle: &SshHandle, tunnel: &Tunnel) -> Result<()> {
    let host = tunnel.listen_host.trim();
    let port = tunnel.listen_port as u32;
    let (known, standing) = {
        let mut forwards = handle.shared.remote_forwards.lock().unwrap();
        let forward = forwards.entry(port).or_default();
        let known = forward.hosts.iter().any(|known| known == host);
        if !known {
            // (Antes de pedirlo: si se abandona a medias, se sabrá que hay que
            // quitarlo.)
            forward.hosts.push(host.to_string());
        }
        (known, known && forward.target.is_none())
    };
    let answer = handle.tcpip_forward(host, port).await;
    if answer.is_err() && !standing {
        if !known {
            forget(handle, port, host);
        }
        bail!(
            "{}",
            trf!(
                "el servidor rechazó escuchar en {host}:{port} (¿AllowTcpForwarding / \
                 GatewayPorts?)",
                host,
                port = tunnel.listen_port
            )
        );
    }
    if let Some(forward) = handle.shared.remote_forwards.lock().unwrap().get_mut(&port) {
        forward.target = Some((tunnel.target_host.trim().to_string(), tunnel.target_port));
    }
    Ok(())
}

async fn listen(handle: SshHandle, tunnel: Tunnel) -> Result<Option<JoinHandle<()>>> {
    let addr = (tunnel.listen_host.trim().to_string(), tunnel.listen_port);
    let listener = TcpListener::bind((addr.0.as_str(), addr.1))
        .await
        .map_err(|e| {
            anyhow::anyhow!(
                "{}",
                trf!(
                    "no se pudo escuchar en {host}:{port}: {e}",
                    host = addr.0,
                    port = addr.1,
                    e
                )
            )
        })?;
    Ok(Some(tokio::spawn(async move {
        loop {
            let Ok((socket, peer)) = listener.accept().await else {
                break;
            };
            let handle = handle.clone();
            let tunnel = tunnel.clone();
            tokio::spawn(async move {
                let _ = socket.set_nodelay(true);
                let _ = serve(handle, tunnel, socket, peer).await;
            });
        }
    })))
}

async fn serve(
    handle: SshHandle,
    tunnel: Tunnel,
    mut socket: TcpStream,
    peer: std::net::SocketAddr,
) -> Result<()> {
    let (host, port) = match tunnel.kind {
        TunnelKind::Dynamic => match socks5_request(&mut socket).await {
            Ok((host, port)) => (known_name(host), port),
            Err(e) => return Err(e),
        },
        _ => (tunnel.target_host.trim().to_string(), tunnel.target_port),
    };
    let opened = handle
        .channel_open_direct_tcpip(host, port as u32, peer.ip().to_string(), peer.port() as u32)
        .await;
    let channel = match opened {
        Ok(c) => c,
        Err(e) => {
            if tunnel.kind == TunnelKind::Dynamic {
                // Respuesta SOCKS5: conexión rechazada.
                let _ = socket.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await;
            }
            return Err(e.into());
        }
    };
    if tunnel.kind == TunnelKind::Dynamic {
        socket.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    }
    let mut stream = channel.into_stream();
    tokio::io::copy_bidirectional(&mut socket, &mut stream).await?;
    Ok(())
}

/// El nombre con el que se le pide un equipo al servidor. `app.localhost` y
/// los demás de esa forma son siempre la propia máquina, pero lo saben los
/// navegadores: muchos servidores no encuentran ese nombre, así que se les
/// pide `localhost`. (La página lo sigue viendo entero: va en la petición.)
fn known_name(host: String) -> String {
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    if name.ends_with(".localhost") {
        "localhost".to_string()
    } else {
        host
    }
}

/// Negociación SOCKS5 (sin autenticación, solo CONNECT). Devuelve el destino.
pub async fn socks5_request<S>(socket: &mut S) -> Result<(String, u16)>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut head = [0u8; 2];
    socket.read_exact(&mut head).await?;
    if head[0] != 5 {
        bail!("no es SOCKS5");
    }
    let mut methods = vec![0u8; head[1] as usize];
    socket.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        socket.write_all(&[5, 0xFF]).await?;
        bail!("el cliente SOCKS exige autenticación");
    }
    socket.write_all(&[5, 0]).await?;

    let mut req = [0u8; 4];
    socket.read_exact(&mut req).await?;
    if req[0] != 5 || req[1] != 1 {
        // Orden no soportada (solo CONNECT).
        socket.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        bail!("orden SOCKS no soportada");
    }
    let host = match req[3] {
        1 => {
            let mut ip = [0u8; 4];
            socket.read_exact(&mut ip).await?;
            std::net::Ipv4Addr::from(ip).to_string()
        }
        3 => {
            let len = socket.read_u8().await? as usize;
            let mut name = vec![0u8; len];
            socket.read_exact(&mut name).await?;
            String::from_utf8(name).map_err(|_| anyhow::anyhow!("nombre de host no válido"))?
        }
        4 => {
            let mut ip = [0u8; 16];
            socket.read_exact(&mut ip).await?;
            std::net::Ipv6Addr::from(ip).to_string()
        }
        _ => {
            socket.write_all(&[5, 8, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            bail!("tipo de dirección SOCKS no soportado");
        }
    };
    let port = socket.read_u16().await?;
    if host.is_empty() || port == 0 {
        bail!("destino SOCKS no válido");
    }
    Ok((host, port))
}

/// Atiende un canal abierto por el servidor para un reenvío remoto: lo une
/// con el destino local configurado.
pub async fn serve_remote<S>(mut channel: S, target: (String, u16)) -> Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut local = TcpStream::connect((target.0.as_str(), target.1)).await?;
    let _ = local.set_nodelay(true);
    tokio::io::copy_bidirectional(&mut channel, &mut local).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn socks5_handshake() {
        // Dominio.
        let (mut client, mut server) = tokio::io::duplex(256);
        let task = tokio::spawn(async move { socks5_request(&mut server).await });
        client.write_all(&[5, 1, 0]).await.unwrap();
        let mut resp = [0u8; 2];
        client.read_exact(&mut resp).await.unwrap();
        assert_eq!(resp, [5, 0]);
        client.write_all(&[5, 1, 0, 3, 11]).await.unwrap();
        client.write_all(b"example.org").await.unwrap();
        client.write_all(&443u16.to_be_bytes()).await.unwrap();
        assert_eq!(
            task.await.unwrap().unwrap(),
            ("example.org".to_string(), 443)
        );

        // IPv4.
        let (mut client, mut server) = tokio::io::duplex(256);
        let task = tokio::spawn(async move { socks5_request(&mut server).await });
        client
            .write_all(&[5, 2, 2, 0, 5, 1, 0, 1, 10, 0, 0, 7, 0, 22])
            .await
            .unwrap();
        assert_eq!(task.await.unwrap().unwrap(), ("10.0.0.7".to_string(), 22));

        // SOCKS4, autenticación obligatoria y BIND se rechazan.
        for bytes in [&[4u8, 1][..], &[5, 1, 2][..], &[5, 1, 0, 5, 2, 0, 1][..]] {
            let (mut client, mut server) = tokio::io::duplex(256);
            let task = tokio::spawn(async move { socks5_request(&mut server).await });
            client.write_all(bytes).await.unwrap();
            assert!(task.await.unwrap().is_err());
        }
    }

    /// Los nombres de `localhost` se piden de la forma que entiende
    /// cualquier servidor; los demás, tal cual.
    #[test]
    fn localhost_names_are_asked_as_localhost() {
        for host in ["app.localhost", "a.b.LocalHost", "app.localhost."] {
            assert_eq!(known_name(host.into()), "localhost", "{host}");
        }
        for host in [
            "localhost",
            "127.0.0.1",
            "::1",
            "milocalhost",
            "localhost.lan",
            "web",
        ] {
            assert_eq!(known_name(host.into()), host);
        }
    }
}
