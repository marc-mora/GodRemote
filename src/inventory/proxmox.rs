//! Proxmox VE: las máquinas virtuales y contenedores de un clúster,
//! preguntando por SSH a un nodo que ya está en el árbol.
//!
//! La orden es siempre la misma, [`RESOURCES`], y da nombres y estado. La
//! dirección no viene: si se pide, se pregunta al agente invitado de cada
//! máquina encendida (`…/agent/network-get-interfaces`) y a cada contenedor
//! (`…/interfaces`); el nodo y el número de la máquina con los que se
//! forma esa orden salen de la respuesta del propio nodo y se comprueban
//! antes (letras, cifras, puntos y guiones; un número). Lo que no da
//! dirección se queda con su nombre como dirección.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use russh::{ChannelMsg, Disconnect};
use serde_json::Value as Json;

use super::{Failure, FailureKind, Found, Harvest, Inventory};
use crate::i18n::tr;
use crate::model::Protocol;
use crate::ssh::{Endpoint, Prompter, SshHandle};

/// La orden que da las máquinas del clúster.
pub const RESOURCES: &str = "pvesh get /cluster/resources --type vm --output-format json";
/// Máquinas a las que se pregunta su dirección, como mucho.
pub const MAX_AGENT_QUERIES: usize = 200;
/// Preguntas a la vez por la misma conexión.
const PARALLEL: usize = 4;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(60);
const RESOURCES_TIMEOUT: Duration = Duration::from_secs(60);
const AGENT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUTPUT: usize = 16 * 1024 * 1024;
const MAX_AGENT_OUTPUT: usize = 1024 * 1024;

/// Una máquina del clúster.
#[derive(Debug, Clone, PartialEq)]
pub struct Vm {
    /// `qemu/100`, `lxc/101`.
    pub id: String,
    /// `qemu` o `lxc`.
    pub kind: String,
    pub vmid: u64,
    pub name: String,
    pub node: String,
    pub status: String,
    pub tags: Vec<String>,
    pub pool: String,
}

impl Vm {
    pub fn running(&self) -> bool {
        self.status == "running"
    }
}

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
    value
        .get(key)
        .and_then(Json::as_str)
        .map(str::trim)
        .unwrap_or_default()
}

/// Lee la salida de [`RESOURCES`]. Las plantillas no son máquinas.
pub fn parse_resources(json: &Json) -> Result<Vec<Vm>, String> {
    let Some(list) = json.as_array() else {
        return Err(tr("se esperaba una lista de máquinas").into());
    };
    let mut out = vec![];
    for item in list {
        let kind = text(item, "type");
        if kind != "qemu" && kind != "lxc" {
            continue;
        }
        if item
            .get("template")
            .is_some_and(|t| t.as_u64() == Some(1) || t.as_bool() == Some(true))
        {
            continue;
        }
        let Some(vmid) = item.get("vmid").and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        }) else {
            continue;
        };
        let id = match text(item, "id") {
            "" => format!("{kind}/{vmid}"),
            id => id.to_string(),
        };
        out.push(Vm {
            id,
            kind: kind.to_string(),
            vmid,
            name: text(item, "name").to_string(),
            node: text(item, "node").to_string(),
            status: text(item, "status").to_string(),
            tags: text(item, "tags")
                .split([';', ',', ' '])
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect(),
            pool: text(item, "pool").to_string(),
        });
    }
    Ok(out)
}

/// Un nombre de nodo que se puede poner en una orden.
fn safe_node(node: &str) -> bool {
    !node.is_empty()
        && node.len() <= 63
        && !node.starts_with('-')
        && node
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

/// La orden que pregunta su dirección a una máquina encendida, si se puede
/// formar con seguridad.
pub fn address_command(vm: &Vm) -> Option<String> {
    if !vm.running() || !safe_node(&vm.node) {
        return None;
    }
    let path = match vm.kind.as_str() {
        "qemu" => "agent/network-get-interfaces",
        "lxc" => "interfaces",
        _ => return None,
    };
    Some(format!(
        "pvesh get /nodes/{}/{}/{}/{path} --output-format json",
        vm.node, vm.kind, vm.vmid
    ))
}

/// Interfaces que no suelen ser la dirección del equipo.
fn secondary(name: &str) -> bool {
    [
        "lo", "docker", "br-", "veth", "virbr", "cni", "flannel", "tun", "tap", "kube",
    ]
    .iter()
    .any(|p| name.starts_with(p))
}

/// La mejor dirección de una lista de (interfaz, dirección): IPv4 que no sea
/// de bucle ni de enlace local, de una interfaz principal; si no, IPv6
/// global.
fn best(addresses: &[(String, String)]) -> Option<String> {
    let usable_v4 = |ip: &str| {
        ip.parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified())
    };
    let usable_v6 = |ip: &str| {
        ip.parse::<std::net::Ipv6Addr>().is_ok_and(|ip| {
            !ip.is_loopback() && !ip.is_unspecified() && (ip.segments()[0] & 0xffc0) != 0xfe80
        })
    };
    let pick = |main_only: bool, good: &dyn Fn(&str) -> bool| {
        addresses
            .iter()
            .filter(|(name, _)| !main_only || !secondary(name))
            .find(|(_, ip)| good(ip))
            .map(|(_, ip)| ip.clone())
    };
    pick(true, &usable_v4)
        .or_else(|| pick(false, &usable_v4))
        .or_else(|| pick(true, &usable_v6))
        .or_else(|| pick(false, &usable_v6))
}

/// La dirección que da el agente invitado de QEMU.
pub fn parse_agent(json: &Json) -> Option<String> {
    let list = json.get("result").unwrap_or(json).as_array()?;
    let mut addresses = vec![];
    for interface in list {
        let name = text(interface, "name").to_string();
        for address in interface
            .get("ip-addresses")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
        {
            addresses.push((name.clone(), text(address, "ip-address").to_string()));
        }
    }
    best(&addresses)
}

/// La dirección de un contenedor (`inet`: «10.0.0.5/24»).
pub fn parse_lxc(json: &Json) -> Option<String> {
    let list = json.as_array()?;
    let mut addresses = vec![];
    for interface in list {
        let name = text(interface, "name").to_string();
        for key in ["inet", "inet6"] {
            for address in text(interface, key).split([' ', ',']) {
                let ip = address.split('/').next().unwrap_or_default();
                if !ip.is_empty() {
                    addresses.push((name.clone(), ip.to_string()));
                }
            }
        }
    }
    best(&addresses)
}

/// Las máquinas como equipos; `addresses`, las que se han averiguado (por
/// su `id`).
pub fn to_harvest(vms: &[Vm], addresses: &HashMap<String, String>) -> Harvest {
    let mut harvest = Harvest::default();
    for vm in vms {
        let host = addresses
            .get(&vm.id)
            .cloned()
            .unwrap_or_else(|| vm.name.clone());
        if !super::valid_host(&host) {
            harvest.dropped += 1;
            continue;
        }
        let mut tags = vm.tags.clone();
        if !vm.pool.is_empty() {
            tags.push(format!("pool={}", vm.pool));
        }
        harvest.hosts.push(Found {
            key: vm.id.clone(),
            name: if vm.name.is_empty() {
                vm.id.clone()
            } else {
                vm.name.clone()
            },
            host,
            protocol: Protocol::Ssh,
            tags,
            stopped: !vm.running(),
            facts: [
                "Proxmox VE".to_string(),
                format!("{} {}", vm.kind, vm.vmid),
                vm.node.clone(),
                vm.status.clone(),
            ]
            .into_iter()
            .filter(|f| !f.trim().is_empty())
            .collect(),
            ..Default::default()
        });
    }
    harvest
        .hosts
        .sort_by(|a, b| (a.name.to_lowercase(), &a.key).cmp(&(b.name.to_lowercase(), &b.key)));
    harvest
}

/// Lanza una orden por la conexión y devuelve su código, su salida y sus
/// errores (acotados).
async fn exec(
    handle: &SshHandle,
    command: &str,
    max: usize,
) -> anyhow::Result<(Option<u32>, Vec<u8>, Vec<u8>)> {
    let mut channel = handle.channel_open_session().await?;
    channel.exec(true, command.as_bytes()).await?;
    let (mut out, mut err, mut code) = (vec![], vec![], None);
    let mut accepted = false;
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => accepted = true,
            Some(ChannelMsg::Failure) if !accepted => {
                anyhow::bail!("{}", tr("el servidor no aceptó ejecutar la orden"))
            }
            Some(ChannelMsg::Data { data }) => {
                if out.len() + data.len() > max {
                    anyhow::bail!("{}", tr("ha devuelto demasiado"));
                }
                out.extend_from_slice(&data);
            }
            Some(ChannelMsg::ExtendedData { data, .. }) => {
                let room = (64 * 1024usize).saturating_sub(err.len());
                err.extend_from_slice(&data[..data.len().min(room)]);
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status),
            Some(ChannelMsg::ExitSignal { .. }) => code = Some(128),
            Some(ChannelMsg::Close) | None => break,
            Some(_) => {}
        }
    }
    Ok((code, out, err))
}

fn failure(kind: FailureKind, command: &str, detail: String) -> Failure {
    Failure {
        kind,
        tool: "pvesh".into(),
        command: command.to_string(),
        code: None,
        detail,
    }
}

/// Conecta con el nodo (`endpoint`, con sus saltos y secretos), pregunta y
/// devuelve lo que ha dado, con los secretos validados que el usuario haya
/// pedido guardar.
pub async fn harvest(
    endpoint: Endpoint,
    prompter: Prompter,
    inventory: Inventory,
) -> (Result<Harvest, Failure>, Vec<(String, String)>) {
    let node_name = endpoint.session.display_name();
    let status = |_text: String| {};
    let connected = match tokio::time::timeout(
        CONNECT_TIMEOUT,
        crate::ssh::connect_endpoint(&endpoint, &prompter, &status),
    )
    .await
    {
        Ok(Ok(connected)) => connected,
        Ok(Err(e)) => {
            return (
                Err(Failure {
                    kind: FailureKind::Connection,
                    tool: "ssh".into(),
                    command: node_name,
                    code: None,
                    detail: super::run::clean_output(format!("{e:#}").as_bytes(), 6),
                }),
                vec![],
            );
        }
        Err(_) => {
            return (
                Err(Failure {
                    kind: FailureKind::Timeout,
                    tool: "ssh".into(),
                    command: node_name,
                    code: None,
                    detail: String::new(),
                }),
                vec![],
            );
        }
    };
    let secrets = connected.to_save;
    let handle = connected.handle;
    let result = ask(&handle, &inventory).await;
    let _ = handle.disconnect(Disconnect::ByApplication, "", "es").await;
    (result, secrets)
}

async fn ask(handle: &SshHandle, inventory: &Inventory) -> Result<Harvest, Failure> {
    let (code, out, err) =
        match tokio::time::timeout(RESOURCES_TIMEOUT, exec(handle, RESOURCES, MAX_OUTPUT)).await {
            Ok(Ok(done)) => done,
            Ok(Err(e)) => {
                return Err(failure(FailureKind::Failed, RESOURCES, format!("{e:#}")));
            }
            Err(_) => return Err(failure(FailureKind::Timeout, RESOURCES, String::new())),
        };
    if code != Some(0) {
        let mut detail = super::run::clean_output(&err, 12);
        if detail.is_empty() {
            detail = super::run::clean_output(&out, 12);
        }
        // Sin pvesh: no es un nodo Proxmox.
        let missing = code == Some(127) || detail.contains("not found");
        return Err(Failure {
            kind: if missing {
                FailureKind::Missing
            } else {
                FailureKind::Failed
            },
            tool: "pvesh".into(),
            command: RESOURCES.into(),
            code: code.map(|c| c as i32),
            detail,
        });
    }
    let json: Json = serde_json::from_slice(&out)
        .map_err(|e| failure(FailureKind::BadOutput, RESOURCES, e.to_string()))?;
    let vms = parse_resources(&json).map_err(|e| failure(FailureKind::BadOutput, RESOURCES, e))?;
    let mut addresses = HashMap::new();
    if inventory.guest_agent {
        let wanted: Vec<(String, String, String)> = vms
            .iter()
            .filter_map(|vm| Some((vm.id.clone(), vm.kind.clone(), address_command(vm)?)))
            .take(MAX_AGENT_QUERIES)
            .collect();
        let turns = Arc::new(tokio::sync::Semaphore::new(PARALLEL));
        let mut tasks = vec![];
        for (id, kind, command) in wanted {
            let handle = handle.clone();
            let turns = turns.clone();
            tasks.push(tokio::spawn(async move {
                let _turn = turns.acquire_owned().await.ok()?;
                let (code, out, _) =
                    tokio::time::timeout(AGENT_TIMEOUT, exec(&handle, &command, MAX_AGENT_OUTPUT))
                        .await
                        .ok()?
                        .ok()?;
                // Sin agente (o apagado) contesta con error: no pasa nada.
                if code != Some(0) {
                    return None;
                }
                let json: Json = serde_json::from_slice(&out).ok()?;
                let address = if kind == "qemu" {
                    parse_agent(&json)
                } else {
                    parse_lxc(&json)
                }?;
                Some((id, address))
            }));
        }
        for task in tasks {
            if let Ok(Some((id, address))) = task.await {
                addresses.insert(id, address);
            }
        }
    }
    Ok(to_harvest(&vms, &addresses))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_only_built_from_safe_values() {
        let vm = |node: &str, kind: &str, status: &str| Vm {
            id: format!("{kind}/100"),
            kind: kind.into(),
            vmid: 100,
            name: "web".into(),
            node: node.into(),
            status: status.into(),
            tags: vec![],
            pool: String::new(),
        };
        assert_eq!(
            address_command(&vm("pve1", "qemu", "running")).as_deref(),
            Some(
                "pvesh get /nodes/pve1/qemu/100/agent/network-get-interfaces --output-format json"
            )
        );
        assert_eq!(
            address_command(&vm("pve-2.lan", "lxc", "running")).as_deref(),
            Some("pvesh get /nodes/pve-2.lan/lxc/100/interfaces --output-format json")
        );
        for node in ["pve1; rm -rf /", "$(id)", "-x", "", "a/b"] {
            assert_eq!(
                address_command(&vm(node, "qemu", "running")),
                None,
                "{node}"
            );
        }
        assert_eq!(address_command(&vm("pve1", "qemu", "stopped")), None);
        assert_eq!(address_command(&vm("pve1", "openvz", "running")), None);
    }

    #[test]
    fn addresses_from_the_guest_agent_and_containers() {
        let agent = serde_json::json!({"result": [
            {"name": "lo", "ip-addresses": [{"ip-address": "127.0.0.1", "ip-address-type": "ipv4"}]},
            {"name": "docker0", "ip-addresses": [{"ip-address": "172.17.0.1", "ip-address-type": "ipv4"}]},
            {"name": "eth0", "ip-addresses": [
                {"ip-address": "fe80::1", "ip-address-type": "ipv6"},
                {"ip-address": "192.168.1.50", "ip-address-type": "ipv4"}]}
        ]});
        assert_eq!(parse_agent(&agent).as_deref(), Some("192.168.1.50"));
        let only_v6 = serde_json::json!({"result": [
            {"name": "eth0", "ip-addresses": [
                {"ip-address": "fe80::1", "ip-address-type": "ipv6"},
                {"ip-address": "2001:db8::5", "ip-address-type": "ipv6"}]}
        ]});
        assert_eq!(parse_agent(&only_v6).as_deref(), Some("2001:db8::5"));
        let lxc = serde_json::json!([
            {"name": "lo", "inet": "127.0.0.1/8", "hwaddr": "00:00:00:00:00:00"},
            {"name": "eth0", "inet": "10.0.0.5/24", "inet6": "fe80::2/64", "hwaddr": "bc:24:11:00:00:01"}
        ]);
        assert_eq!(parse_lxc(&lxc).as_deref(), Some("10.0.0.5"));
        assert_eq!(parse_agent(&serde_json::json!({"result": []})), None);
    }
}
