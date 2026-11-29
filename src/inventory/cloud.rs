//! Las nubes, a través de su herramienta oficial ya instalada y con la
//! sesión iniciada en este equipo: AWS (`aws ec2 describe-instances`),
//! Azure (`az vm list -d`) y Google Cloud (`gcloud compute instances
//! list`). GodRemote no guarda credenciales de nube ni habla con sus API:
//! lanza la orden (siempre la misma; el perfil, la región o el proyecto van
//! como argumentos sueltos) y lee el JSON que escribe.
//!
//! De cada instancia: nombre, dirección (pública o privada, a elegir),
//! estado (las paradas, tenues o fuera) y sus etiquetas, que pasan a ser
//! etiquetas de GodRemote (`clave=valor`). Las de Windows se abren por
//! RDP; las demás, por SSH.

use serde_json::Value as Json;

use super::{AddressChoice, Failure, Found, Harvest, Inventory, SourceKind, Tools};
use crate::model::Protocol;
use crate::trf;

/// Variables que quitan colores, paginadores y preguntas.
const AWS_ENV: [(&str, &str); 2] = [("AWS_PAGER", ""), ("AWS_CLI_AUTO_PROMPT", "off")];
const AZ_ENV: [(&str, &str); 2] = [
    ("AZURE_CORE_ONLY_SHOW_ERRORS", "true"),
    ("AZURE_CORE_NO_COLOR", "true"),
];
const GCLOUD_ENV: [(&str, &str); 2] = [
    ("CLOUDSDK_CORE_DISABLE_PROMPTS", "1"),
    ("CLOUDSDK_CORE_VERBOSITY", "error"),
];

/// Una opción del usuario (perfil, región…): `None` si está vacía. Va como
/// un argumento suelto, pero aun así no puede parecer otra opción ni llevar
/// nada raro.
fn option(value: &str, what: &str) -> Result<Option<String>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let fine = value.chars().count() <= 128
        && !value.starts_with('-')
        && value.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(c, ' ' | '-' | '_' | '.' | ':' | '+' | '@' | '(' | ')' | '/')
        });
    if fine {
        Ok(Some(value.to_string()))
    } else {
        Err(trf!("Valor no válido para {what}: «{value}»", what, value))
    }
}

/// El programa y sus argumentos para una nube.
pub fn command(inventory: &Inventory) -> Result<(&'static str, Vec<String>), String> {
    let mut args: Vec<String>;
    let program = match inventory.kind {
        SourceKind::Aws => {
            args = ["ec2", "describe-instances", "--output", "json"]
                .map(String::from)
                .into();
            if let Some(profile) = option(&inventory.profile, crate::i18n::tr("el perfil"))? {
                args.extend(["--profile".into(), profile]);
            }
            if let Some(region) = option(&inventory.region, crate::i18n::tr("la región"))? {
                args.extend(["--region".into(), region]);
            }
            "aws"
        }
        SourceKind::Azure => {
            args = ["vm", "list", "-d", "-o", "json"].map(String::from).into();
            if let Some(subscription) =
                option(&inventory.subscription, crate::i18n::tr("la suscripción"))?
            {
                args.extend(["--subscription".into(), subscription]);
            }
            if let Some(group) = option(
                &inventory.resource_group,
                crate::i18n::tr("el grupo de recursos"),
            )? {
                args.extend(["--resource-group".into(), group]);
            }
            "az"
        }
        SourceKind::Gcloud => {
            args = ["compute", "instances", "list", "--format=json"]
                .map(String::from)
                .into();
            if let Some(project) = option(&inventory.project, crate::i18n::tr("el proyecto"))? {
                args.extend(["--project".into(), project]);
            }
            "gcloud"
        }
        SourceKind::Ansible | SourceKind::Proxmox => {
            return Err(crate::i18n::tr("No es una nube").into());
        }
    };
    Ok((program, args))
}

/// Pregunta a la nube de la definición.
pub fn harvest(inventory: &Inventory, tools: &Tools) -> Result<Harvest, Failure> {
    let (program, args) = command(inventory).map_err(Failure::source)?;
    let env: &[(&str, &str)] = match inventory.kind {
        SourceKind::Aws => &AWS_ENV,
        SourceKind::Azure => &AZ_ENV,
        _ => &GCLOUD_ENV,
    };
    let output = tools.run(program, &args, env)?;
    let shown = super::run::display(program, &args);
    let json: Json = serde_json::from_slice(&output)
        .map_err(|e| Failure::bad_output(program, &shown, e.to_string()))?;
    let parsed = match inventory.kind {
        SourceKind::Aws => parse_aws(&json, inventory.address),
        SourceKind::Azure => parse_azure(&json, inventory.address),
        _ => parse_gcloud(&json, inventory.address),
    };
    parsed.map_err(|e| Failure::bad_output(program, &shown, e))
}

fn text<'a>(value: &'a Json, path: &[&str]) -> &'a str {
    let mut current = value;
    for key in path {
        match current.get(key) {
            Some(next) => current = next,
            None => return "",
        }
    }
    current.as_str().map(str::trim).unwrap_or_default()
}

/// La dirección que toca: la elegida o, si no tiene, la otra.
fn pick(choice: AddressChoice, public: &[&str], private: &[&str]) -> String {
    let first = |list: &[&str]| list.iter().find(|a| !a.is_empty()).map(|a| a.to_string());
    match choice {
        AddressChoice::Public => first(public).or_else(|| first(private)),
        AddressChoice::Private => first(private).or_else(|| first(public)),
    }
    .unwrap_or_default()
}

/// Una etiqueta de la nube como etiqueta de GodRemote.
fn cloud_tag(key: &str, value: &str) -> String {
    if value.trim().is_empty() {
        key.trim().to_string()
    } else {
        format!("{}={}", key.trim(), value.trim())
    }
}

/// El último trozo de una URL de Google (`…/zones/europe-west1-b`).
fn last_segment(text: &str) -> &str {
    text.rsplit('/').next().unwrap_or(text)
}

fn sorted(mut harvest: Harvest) -> Harvest {
    harvest
        .hosts
        .sort_by(|a, b| (a.name.to_lowercase(), &a.key).cmp(&(b.name.to_lowercase(), &b.key)));
    harvest
}

/// `aws ec2 describe-instances --output json`.
pub fn parse_aws(json: &Json, choice: AddressChoice) -> Result<Harvest, String> {
    let Some(reservations) = json.get("Reservations").and_then(Json::as_array) else {
        return Err(crate::i18n::tr("falta «Reservations»").into());
    };
    let mut harvest = Harvest::default();
    for instance in reservations
        .iter()
        .filter_map(|r| r.get("Instances").and_then(Json::as_array))
        .flatten()
    {
        let id = text(instance, &["InstanceId"]);
        let state = text(instance, &["State", "Name"]);
        if id.is_empty() {
            harvest.dropped += 1;
            continue;
        }
        // Las terminadas ya no existen (la consola las enseña un rato).
        if state == "terminated" {
            continue;
        }
        let mut name = String::new();
        let mut tags = vec![];
        for tag in instance
            .get("Tags")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
        {
            let (key, value) = (text(tag, &["Key"]), text(tag, &["Value"]));
            if key == "Name" {
                name = value.to_string();
            } else if !key.is_empty() && !key.starts_with("aws:") {
                tags.push(cloud_tag(key, value));
            }
        }
        let host = pick(
            choice,
            &[
                text(instance, &["PublicIpAddress"]),
                text(instance, &["PublicDnsName"]),
            ],
            &[
                text(instance, &["PrivateIpAddress"]),
                text(instance, &["PrivateDnsName"]),
            ],
        );
        if host.is_empty() {
            harvest.dropped += 1;
            continue;
        }
        let windows = text(instance, &["Platform"]).eq_ignore_ascii_case("windows")
            || text(instance, &["PlatformDetails"])
                .to_lowercase()
                .starts_with("windows");
        harvest.hosts.push(Found {
            key: id.to_string(),
            name: if name.is_empty() {
                id.to_string()
            } else {
                name
            },
            host,
            protocol: if windows {
                Protocol::Rdp
            } else {
                Protocol::Ssh
            },
            tags,
            stopped: state != "running",
            facts: [
                "AWS EC2",
                id,
                text(instance, &["InstanceType"]),
                text(instance, &["Placement", "AvailabilityZone"]),
                state,
            ]
            .iter()
            .filter(|f| !f.is_empty())
            .map(|f| f.to_string())
            .collect(),
            ..Default::default()
        });
    }
    Ok(sorted(harvest))
}

/// `az vm list -d -o json` (con `-d`, el estado y las direcciones).
pub fn parse_azure(json: &Json, choice: AddressChoice) -> Result<Harvest, String> {
    let Some(vms) = json.as_array() else {
        return Err(crate::i18n::tr("se esperaba una lista de máquinas").into());
    };
    let mut harvest = Harvest::default();
    let split = |value: &str| -> Vec<String> {
        value
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };
    for vm in vms {
        let key = match text(vm, &["vmId"]) {
            "" => text(vm, &["id"]).to_lowercase(),
            id => id.to_string(),
        };
        let name = text(vm, &["name"]);
        if key.is_empty() || name.is_empty() {
            harvest.dropped += 1;
            continue;
        }
        let public = split(text(vm, &["publicIps"]));
        let private = split(text(vm, &["privateIps"]));
        let fqdns = split(text(vm, &["fqdns"]));
        // (Mejor la IP pública que el nombre: el nombre puede no estar en el
        // DNS de este equipo.)
        let public_side: Vec<&str> = public
            .iter()
            .chain(fqdns.iter())
            .map(String::as_str)
            .collect();
        let private_side: Vec<&str> = private.iter().map(String::as_str).collect();
        let host = pick(choice, &public_side, &private_side);
        if host.is_empty() {
            harvest.dropped += 1;
            continue;
        }
        let power = text(vm, &["powerState"]);
        // (El usuario que se creó con la máquina: a la vista en sus notas,
        // pero el de la carpeta manda.)
        let admin = match text(vm, &["osProfile", "adminUsername"]) {
            "" => String::new(),
            user => format!("adminUsername={user}"),
        };
        let mut tags = vec![];
        if let Some(map) = vm.get("tags").and_then(Json::as_object) {
            for (key, value) in map {
                tags.push(cloud_tag(key, value.as_str().unwrap_or_default()));
            }
        }
        let windows =
            text(vm, &["storageProfile", "osDisk", "osType"]).eq_ignore_ascii_case("windows");
        harvest.hosts.push(Found {
            key,
            name: name.to_string(),
            host,
            protocol: if windows {
                Protocol::Rdp
            } else {
                Protocol::Ssh
            },
            tags,
            stopped: !power.is_empty() && !power.eq_ignore_ascii_case("vm running"),
            facts: [
                "Azure",
                text(vm, &["resourceGroup"]),
                text(vm, &["location"]),
                text(vm, &["hardwareProfile", "vmSize"]),
                power,
                admin.as_str(),
            ]
            .iter()
            .filter(|f| !f.is_empty())
            .map(|f| f.to_string())
            .collect(),
            ..Default::default()
        });
    }
    Ok(sorted(harvest))
}

/// `gcloud compute instances list --format=json`.
pub fn parse_gcloud(json: &Json, choice: AddressChoice) -> Result<Harvest, String> {
    let Some(instances) = json.as_array() else {
        return Err(crate::i18n::tr("se esperaba una lista de máquinas").into());
    };
    let mut harvest = Harvest::default();
    for instance in instances {
        let key = match instance.get("id") {
            Some(Json::String(id)) => id.trim().to_string(),
            Some(Json::Number(id)) => id.to_string(),
            _ => text(instance, &["selfLink"]).to_string(),
        };
        let name = text(instance, &["name"]);
        if key.is_empty() || name.is_empty() {
            harvest.dropped += 1;
            continue;
        }
        let nics: Vec<&Json> = instance
            .get("networkInterfaces")
            .and_then(Json::as_array)
            .map(|list| list.iter().collect())
            .unwrap_or_default();
        let private: Vec<&str> = nics.iter().map(|nic| text(nic, &["networkIP"])).collect();
        let public: Vec<&str> = nics
            .iter()
            .filter_map(|nic| nic.get("accessConfigs").and_then(Json::as_array))
            .flatten()
            .map(|config| text(config, &["natIP"]))
            .collect();
        let host = pick(choice, &public, &private);
        if host.is_empty() {
            harvest.dropped += 1;
            continue;
        }
        let status = text(instance, &["status"]);
        let mut tags = vec![];
        if let Some(labels) = instance.get("labels").and_then(Json::as_object) {
            for (key, value) in labels {
                tags.push(cloud_tag(key, value.as_str().unwrap_or_default()));
            }
        }
        for item in instance
            .get("tags")
            .and_then(|t| t.get("items"))
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(tag) = item.as_str() {
                tags.push(tag.to_string());
            }
        }
        let disks: Vec<&Json> = instance
            .get("disks")
            .and_then(Json::as_array)
            .map(|list| list.iter().collect())
            .unwrap_or_default();
        let windows = disks.iter().any(|disk| {
            disk.get("licenses")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
                .any(|l| l.as_str().is_some_and(|l| l.contains("/windows-cloud/")))
                || disk
                    .get("guestOsFeatures")
                    .and_then(Json::as_array)
                    .into_iter()
                    .flatten()
                    .any(|f| text(f, &["type"]) == "WINDOWS")
        });
        harvest.hosts.push(Found {
            key,
            name: name.to_string(),
            host,
            protocol: if windows {
                Protocol::Rdp
            } else {
                Protocol::Ssh
            },
            tags,
            stopped: status != "RUNNING",
            facts: [
                "Google Cloud",
                last_segment(text(instance, &["zone"])),
                last_segment(text(instance, &["machineType"])),
                status,
            ]
            .iter()
            .filter(|f| !f.is_empty())
            .map(|f| f.to_string())
            .collect(),
            ..Default::default()
        });
    }
    Ok(sorted(harvest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_go_as_separate_arguments() {
        let inventory = Inventory {
            kind: SourceKind::Aws,
            profile: "prod".into(),
            region: "eu-west-1".into(),
            ..Default::default()
        };
        let (program, args) = command(&inventory).unwrap();
        assert_eq!(program, "aws");
        assert_eq!(
            args,
            [
                "ec2",
                "describe-instances",
                "--output",
                "json",
                "--profile",
                "prod",
                "--region",
                "eu-west-1"
            ]
        );
        for bad in ["--debug", "a;b", "$(id)", "a\"b", "a`b"] {
            let bad = Inventory {
                profile: bad.into(),
                ..inventory.clone()
            };
            assert!(command(&bad).is_err(), "{}", bad.profile);
        }
        let azure = Inventory {
            kind: SourceKind::Azure,
            subscription: "Mi suscripción (pruebas)".into(),
            ..Default::default()
        };
        let (_, args) = command(&azure).unwrap();
        assert_eq!(args[5..], ["--subscription", "Mi suscripción (pruebas)"]);
        let gcp = Inventory {
            kind: SourceKind::Gcloud,
            project: "mi-proyecto-123".into(),
            ..Default::default()
        };
        assert_eq!(
            command(&gcp).unwrap().1,
            [
                "compute",
                "instances",
                "list",
                "--format=json",
                "--project",
                "mi-proyecto-123"
            ]
        );
    }

    #[test]
    fn instances_without_address_or_id_are_left_out() {
        let json = serde_json::json!({"Reservations": [{"Instances": [
            {"InstanceId": "i-1", "State": {"Name": "running"}},
            {"State": {"Name": "running"}, "PrivateIpAddress": "10.0.0.1"},
            {"InstanceId": "i-3", "State": {"Name": "terminated"}, "PrivateIpAddress": "10.0.0.3"}
        ]}]});
        let harvest = parse_aws(&json, AddressChoice::Public).unwrap();
        assert!(harvest.hosts.is_empty());
        assert_eq!(harvest.dropped, 2);
        assert!(parse_aws(&serde_json::json!([]), AddressChoice::Public).is_err());
        assert!(parse_azure(&serde_json::json!({}), AddressChoice::Public).is_err());
        assert_eq!(
            parse_gcloud(&serde_json::json!([]), AddressChoice::Public)
                .unwrap()
                .hosts
                .len(),
            0
        );
    }
}
