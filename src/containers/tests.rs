use super::*;

/// Salidas reales grabadas: Docker 29.9.3 (`docker ps -a --no-trunc --format
/// '{{json .}}'`) y Podman 4.9.3 (`podman ps -a --format json` y con la
/// plantilla de Docker). Los pods siguen el formato de `kubectl get pods -o
/// json` (API v1), escritos a mano.
const DOCKER_29: &str = include_str!("../../tests/containers/docker-29-ps.jsonl");
const PODMAN_49: &str = include_str!("../../tests/containers/podman-4.9-ps.json");
const PODMAN_49_TEMPLATE: &str =
    include_str!("../../tests/containers/podman-4.9-ps-template.jsonl");
const PODS: &str = include_str!("../../tests/containers/kubectl-pods.json");

fn by_name<'a>(list: &'a [Container], name: &str) -> &'a Container {
    list.iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("falta {name}: {list:#?}"))
}

#[test]
fn whitelists_are_strict() {
    assert!(is_container_id("cac2a7a2741f"));
    assert!(is_container_id(
        "cac2a7a2741fe72014f4c361f1ef3da584a0e90a9e8a837301697880a2a40451"
    ));
    for bad in [
        "",
        "cac2a7a2741",
        "CAC2A7A2741F",
        "cac2a7a2741g",
        "cac2a7a2741f;reboot",
        "cac2a7a2741f ",
        "--privileged",
        &"a".repeat(65),
    ] {
        assert!(!is_container_id(bad), "{bad:?}");
    }
    for good in ["default", "kube-system", "a", "x1", &"a".repeat(63)] {
        assert!(is_dns_label(good), "{good:?}");
    }
    for bad in [
        "",
        "-a",
        "a-",
        "Tienda",
        "a_b",
        "a.b",
        "a b",
        "ñ",
        "$(id)",
        &"a".repeat(64),
    ] {
        assert!(!is_dns_label(bad), "{bad:?}");
    }
    assert!(is_dns_subdomain("web-7d4b9c8f6d-x2k9p"));
    assert!(is_dns_subdomain("etcd.nodo-1.example"));
    for bad in ["", ".a", "a..b", "a.", "web;x", "-x", &"a.".repeat(127)] {
        assert!(!is_dns_subdomain(bad), "{bad:?}");
    }
}

#[test]
fn server_texts_are_shown_on_one_clean_line() {
    assert_eq!(shown("  web\n1\t ", 50), "web 1");
    assert_eq!(shown("a\u{1b}[2Jb", 50), "a·[2Jb");
    // Nada que dé la vuelta al texto ni que no se vea.
    assert_eq!(shown("evil\u{202E}gpj.exe\u{200B}", 50), "evil·gpj.exe·");
    assert_eq!(shown(&"x".repeat(10), 4), "xxxx…");
}

#[test]
fn remote_commands_are_quoted_and_refuse_hostile_arguments() {
    let argv = ps_argv("docker", Engine::Docker, true);
    assert_eq!(
        remote_line(&argv, false).unwrap(),
        "exec sh -c 'PATH=\"$PATH:/usr/local/bin:/usr/local/sbin:/snap/bin:/opt/homebrew/bin\"; \
         export PATH; exec \"docker\" \"ps\" \"--no-trunc\" \"--format\" \"{{json .}}\" \"--all\"'"
    );
    let argv = action_argv("podman", Action::Stop, "cac2a7a2741f").unwrap();
    assert!(
        remote_line(&argv, true)
            .unwrap()
            .ends_with("exec \"sudo\" \"-n\" \"podman\" \"stop\" \"cac2a7a2741f\"'")
    );
    // Lo que pudiera salir de las comillas no se compone.
    for hostile in [
        "a'b",
        "a\"b",
        "$(reboot)",
        "`reboot`",
        "a\\b",
        "a!b",
        "a\nb",
        "a\u{202E}b",
        "",
    ] {
        let argv = vec!["docker".to_string(), hostile.to_string()];
        assert_eq!(remote_line(&argv, false), None, "{hostile:?}");
    }
    assert_eq!(remote_line(&[], false), None);
    // La orden de dentro del contenedor sí pasa.
    let shell = shell_argv("docker", "cac2a7a2741f").unwrap();
    assert!(remote_line(&shell, false).unwrap().ends_with(
        "exec \"docker\" \"exec\" \"-it\" \"cac2a7a2741f\" \"sh\" \"-c\" \"if command -v \
             bash >/dev/null 2>&1; then exec bash; else exec sh; fi\"'"
    ));
    // El guion que busca las herramientas no lleva comillas simples dentro.
    let probe = probe_line();
    let inner = probe
        .strip_prefix("exec sh -c '")
        .and_then(|rest| rest.strip_suffix('\''))
        .unwrap();
    assert!(!inner.contains('\'') && !inner.contains('!') && !inner.contains('\\'));
}

#[test]
fn local_commands_survive_the_terminal_splitter() {
    for argv in [
        shell_argv("docker", "cac2a7a2741f").unwrap(),
        kube_shell_argv("kubectl", "tienda", "web-1", "nginx").unwrap(),
        logs_argv("C:\\Program Files\\Docker\\docker.exe", "cac2a7a2741f").unwrap(),
    ] {
        let line = local_line(&argv).unwrap();
        assert_eq!(crate::shells::split_command(&line), argv, "{line}");
    }
    assert_eq!(local_line(&["a\"b".to_string()]), None);
    assert_eq!(local_line(&[]), None);
}

#[test]
fn commands_need_valid_names() {
    assert_eq!(
        logs_argv("docker", "cac2a7a2741f").unwrap(),
        ["docker", "logs", "-f", "--tail", "200", "cac2a7a2741f"]
    );
    assert_eq!(
        action_argv("docker", Action::Restart, "cac2a7a2741f").unwrap(),
        ["docker", "restart", "cac2a7a2741f"]
    );
    assert_eq!(action_argv("docker", Action::Start, "web;reboot"), None);
    assert_eq!(shell_argv("docker", "--privileged"), None);
    assert_eq!(logs_argv("docker", "nombre"), None);
    assert_eq!(
        kube_shell_argv("kubectl", "tienda", "web-1", "nginx").unwrap(),
        [
            "kubectl",
            "exec",
            "-it",
            "-n",
            "tienda",
            "web-1",
            "-c",
            "nginx",
            "--",
            "sh",
            "-c",
            KUBE_SHELL_PICK
        ]
    );
    assert_eq!(
        kube_logs_argv("kubectl", "tienda", "web-1", "nginx").unwrap(),
        [
            "kubectl",
            "logs",
            "-f",
            "--tail=200",
            "-n",
            "tienda",
            "web-1",
            "-c",
            "nginx"
        ]
    );
    for (ns, pod, container) in [
        ("Tienda", "web-1", "nginx"),
        ("tienda", "--all", "nginx"),
        ("tienda", "web-1", "nginx;id"),
        ("tienda", "web 1", "nginx"),
    ] {
        assert_eq!(kube_shell_argv("kubectl", ns, pod, container), None);
        assert_eq!(kube_logs_argv("kubectl", ns, pod, container), None);
    }
    assert_eq!(
        pods_argv("kubectl", &KubeScope::Namespace("tienda".into())).unwrap(),
        [
            "kubectl",
            "get",
            "pods",
            "-o",
            "json",
            "--request-timeout=20s",
            "-n",
            "tienda"
        ]
    );
    assert!(
        pods_argv("kubectl", &KubeScope::All)
            .unwrap()
            .contains(&"--all-namespaces".to_string())
    );
    assert_eq!(
        pods_argv("kubectl", &KubeScope::Namespace("x y".into())),
        None
    );
}

#[test]
fn real_docker_output_is_read() {
    let (list, more) = parse_containers(Engine::Docker, DOCKER_29);
    assert!(!more);
    assert_eq!(list.len(), 4);
    let web = by_name(&list, "gr-web");
    assert_eq!(
        web.id.as_deref(),
        Some("cac2a7a2741fe72014f4c361f1ef3da584a0e90a9e8a837301697880a2a40451")
    );
    assert_eq!(web.short_id(), "cac2a7a2741f");
    assert_eq!(web.image, "alpine:3.20");
    assert_eq!(web.state, RunState::Running);
    assert!(web.status.starts_with("Up "));
    // «2026-11-29 14:30:33 +0000 UTC»
    assert_eq!(web.created, Some(1_795_962_633));
    assert_eq!(by_name(&list, "gr-parado").state, RunState::Exited);
    assert!(by_name(&list, "gr-parado").status.starts_with("Exited (2)"));
    assert_eq!(by_name(&list, "gr-creado").state, RunState::Created);
    assert_eq!(by_name(&list, "gr-pausado").state, RunState::Paused);
    assert!(list.iter().all(Container::actionable));
}

#[test]
fn real_podman_output_is_read() {
    let (list, _) = parse_containers(Engine::Podman, PODMAN_49);
    assert_eq!(list.len(), 5);
    let web = by_name(&list, "gr-web-f7");
    assert_eq!(web.engine, Engine::Podman);
    assert_eq!(web.state, RunState::Running);
    assert_eq!(web.ports, "127.0.0.1:18080->80/tcp, 0.0.0.0:18443->443/udp");
    assert_eq!(web.created, Some(1_795_962_599));
    assert_eq!(web.image, "docker.io/library/alpine:3.20");
    assert_eq!(by_name(&list, "gr-parado-f7").state, RunState::Exited);
    assert_eq!(by_name(&list, "gr-creado-f7").state, RunState::Created);
    assert_eq!(by_name(&list, "gr-pausado-f7").state, RunState::Paused);
    assert!(list.iter().all(Container::actionable));
    // Podman con la plantilla de Docker (lo que contesta si `docker` es
    // Podman): la fecha va como texto y el estado sin descripción.
    let (template, _) = parse_containers(Engine::Docker, PODMAN_49_TEMPLATE);
    assert_eq!(template.len(), list.len());
    let web = by_name(&template, "gr-web-f7");
    assert_eq!(web.created, Some(1_795_962_599));
    assert_eq!(web.ports, "127.0.0.1:18080->80/tcp, 0.0.0.0:18443->443/udp");
    assert_eq!(web.state, RunState::Running);
}

#[test]
fn older_and_odd_formats_are_read() {
    // Docker 20 (formato de su documentación): puertos como texto, sin
    // `State` en versiones muy antiguas.
    let text = concat!(
        r#"{"Command":"\"/docker-entrypoint.…\"","CreatedAt":"2024-01-15 10:23:45 +0100 CET","#,
        r#""ID":"3f4e5d6c7b8a","Image":"nginx:latest","Labels":"","LocalVolumes":"0","#,
        r#""Mounts":"","Names":"web,otro/alias","Networks":"bridge","#,
        r#""Ports":"0.0.0.0:8080->80/tcp, :::8080->80/tcp","RunningFor":"2 hours ago","#,
        r#""Size":"0B","Status":"Up 2 hours (Paused)"}"#,
        "\n",
        "Emulate Docker CLI using podman. Create /etc/containers/nodocker to quiet msg.\n",
        "{roto\n",
        r#"{"ID":"0123456789ab","Names":"/viejo","Status":"Exited (0) 3 days ago"}"#,
        "\n",
    );
    let (list, _) = parse_containers(Engine::Docker, text);
    assert_eq!(list.len(), 2, "{list:#?}");
    let web = by_name(&list, "web");
    assert_eq!(web.ports, "0.0.0.0:8080->80/tcp, :::8080->80/tcp");
    assert_eq!(web.state, RunState::Paused);
    assert_eq!(web.created, Some(1_705_310_625));
    assert_eq!(web.running_for, "2 hours ago");
    assert_eq!(by_name(&list, "viejo").state, RunState::Exited);
}

#[test]
fn hostile_listings_are_shown_without_actions() {
    let text = serde_json::json!([
        {
            "Id": "cac2a7a2741f; reboot",
            "Names": ["web\u{1b}]0;titulo\u{7}\n\u{202E}exe.txt"],
            "Image": "x".repeat(5000),
            "State": "running",
            "Ports": [{"host_port": "nada", "container_port": 80}],
        },
        {"Id": "0123456789ab0123456789ab", "Names": ["infra"], "IsInfra": true},
        {"Id": "ABCDEF012345", "Names": ["mayusculas"], "State": "exited"},
        "no es un objeto",
        {"sin": "nada"},
    ])
    .to_string();
    let (list, _) = parse_containers(Engine::Podman, &text);
    assert_eq!(list.len(), 2, "{list:#?}");
    let first = &list[0];
    assert_eq!(first.id, None);
    assert!(!first.actionable());
    assert!(
        !first
            .name
            .chars()
            .any(|c| c.is_control() || is_invisible(c))
    );
    assert!(first.image.chars().count() <= 161);
    assert_eq!(first.ports, "80/tcp");
    assert_eq!(list[1].id, None);

    // Muchos contenedores: se enseñan los primeros y se avisa.
    let many: String = (0..MAX_CONTAINERS + 5)
        .map(|i| format!("{{\"ID\":\"{i:012x}\",\"Names\":\"c{i}\",\"State\":\"running\"}}\n"))
        .collect();
    let (list, more) = parse_containers(Engine::Docker, &many);
    assert_eq!(list.len(), MAX_CONTAINERS);
    assert!(more);
}

#[test]
fn pods_are_read_like_kubectl_shows_them() {
    let (pods, more) = parse_pods(PODS).unwrap();
    assert!(!more);
    assert_eq!(pods.len(), 5);
    let web = &pods[0];
    assert_eq!(
        (web.namespace.as_str(), web.name.as_str()),
        ("tienda", "web-7d4b9c8f6d-x2k9p")
    );
    assert!(web.valid);
    assert_eq!(web.status, "Running");
    assert_eq!((web.ready, web.containers.len()), (2, 2));
    assert_eq!(web.restarts, 2);
    assert_eq!(web.created, Some(1_795_770_764));
    // Los contenedores van en el orden de la especificación.
    assert_eq!(web.containers[0].name, "nginx");
    assert_eq!(web.containers[1].name, "log-shipper");
    assert!(web.containers.iter().all(|c| c.running && c.valid));
    let worker = &pods[1];
    assert_eq!(worker.status, "CrashLoopBackOff");
    assert_eq!(worker.restarts, 7);
    assert!(!worker.containers[0].running);
    assert_eq!(pods[2].status, "Completed");
    assert_eq!(pods[3].status, "Terminating");
    assert_eq!(pods[3].namespace, "kube-system");
    assert_eq!(pods[4].status, "Pending");
    assert_eq!(pods[4].containers[0].state, "Waiting");

    // Nombres que no cumplen las reglas de Kubernetes: sin acciones.
    let hostile = serde_json::json!({"items": [{
        "metadata": {"name": "web;rm -rf", "namespace": "Tienda\n"},
        "spec": {"containers": [{"name": "a b"}]},
        "status": {"phase": "Running\u{1b}[31m"}
    }]})
    .to_string();
    let (pods, _) = parse_pods(&hostile).unwrap();
    assert!(!pods[0].valid && !pods[0].containers[0].valid);
    assert_eq!(pods[0].namespace, "Tienda");
    assert_eq!(pods[0].status, "Running·[31m");
    assert!(parse_pods("{ roto").is_err());
    assert!(parse_pods("{\"kind\": \"List\"}").is_err());
}

#[test]
fn namespaces_are_filtered() {
    assert_eq!(
        parse_namespaces("default kube-system tienda $(id) Mal default\n"),
        ["default", "kube-system", "tienda"]
    );
}

#[test]
fn the_probe_tells_which_tools_there_are() {
    assert_eq!(
        parse_probe("docker\npodman\nkubectl\n"),
        Tools {
            docker: Some("docker".into()),
            podman: Some("podman".into()),
            kubectl: Some("kubectl".into()),
        }
    );
    // `docker` que es Podman: solo se enseña una vez.
    let tools = parse_probe("docker\npodman\ndocker=podman\n");
    assert_eq!(tools.docker, None);
    assert_eq!(tools.podman.as_deref(), Some("podman"));
    assert_eq!(parse_probe("ruido\n/usr/bin/docker\n"), Tools::default());
}

#[test]
fn failures_are_explained() {
    let out = |stderr: &str, code| Output {
        stderr: stderr.as_bytes().to_vec(),
        code: Some(code),
        ..Default::default()
    };
    let asked = explain(&out("sudo: a password is required\n", 1), true);
    assert!(asked.contains("sudo pide contraseña"), "{asked}");
    assert!(asked.contains("sudo: a password is required"), "{asked}");
    let asked = explain(&out("sudo: se requiere una contraseña\n", 1), true);
    assert!(asked.contains("sudo pide contraseña"), "{asked}");
    let refused = explain(&out("sudo: ana is not in the sudoers file.\n", 1), true);
    assert!(refused.starts_with("sudo no lo permite"), "{refused}");
    assert_eq!(
        explain(&out("sh: 1: exec: sudo: not found\n", 127), true),
        "sudo no está instalado en este equipo"
    );
    let denied = explain(
        &out(
            "permission denied while trying to connect to the docker API at \
             unix:///var/run/docker.sock\n",
            1,
        ),
        false,
    );
    assert!(denied.contains("Usar sudo para docker/podman"), "{denied}");
    let down = explain(
        &out(
            "Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker \
             daemon running?\n",
            1,
        ),
        false,
    );
    assert!(
        down.starts_with("El servicio de Docker no contesta"),
        "{down}"
    );
    assert_eq!(
        explain(&out("\n\x1b[31merror: algo\n", 1), false),
        "·[31merror: algo"
    );
    assert_eq!(explain(&out("", 3), false), "terminó con código 3");
}

#[test]
fn ages_are_short() {
    assert_eq!(age(100, 145), "45 s");
    assert_eq!(age(0, 12 * 60 + 5), "12 min");
    assert_eq!(age(0, 5 * 3600), "5 h");
    assert_eq!(age(0, 3 * 86_400), "3 d");
    assert_eq!(age(100, 50), "0 s");
}

#[test]
fn actions_follow_the_state() {
    assert!(Action::Start.applies(&RunState::Exited));
    assert!(!Action::Start.applies(&RunState::Running));
    assert!(!Action::Start.applies(&RunState::Paused));
    assert!(Action::Stop.applies(&RunState::Running));
    assert!(Action::Restart.applies(&RunState::Paused));
    assert!(!Action::Stop.applies(&RunState::Exited));
    assert!(!Action::Restart.applies(&RunState::Created));
}

#[cfg(unix)]
#[tokio::test]
async fn local_commands_are_bounded() {
    let runner = Runner::Local;
    let argv = |parts: &[&str]| parts.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let out = runner
        .run(
            &argv(&["sh", "-c", "echo hola; echo aviso >&2; exit 3"]),
            false,
            1024,
            Duration::from_secs(20),
        )
        .await
        .unwrap();
    assert_eq!(out.stdout, b"hola\n");
    assert_eq!(out.stderr, b"aviso\n");
    assert_eq!(out.code, Some(3));
    let out = runner
        .run(
            &argv(&["sh", "-c", "head -c 100000 /dev/zero"]),
            false,
            1000,
            Duration::from_secs(20),
        )
        .await
        .unwrap();
    assert!(out.truncated && out.stdout.len() == 1000);
    let error = runner
        .run(
            &argv(&["sleep", "30"]),
            false,
            1000,
            Duration::from_millis(300),
        )
        .await
        .unwrap_err();
    assert!(format!("{error}").contains("no contestó"), "{error}");
    assert!(
        runner
            .run(
                &argv(&["/no/existe/docker"]),
                false,
                10,
                Duration::from_secs(5)
            )
            .await
            .is_err()
    );
}

#[test]
fn the_sudo_option_is_saved_but_not_shared() {
    use crate::model::{Node, Session, Tree};
    // En la configuración se guarda, con su nombre en español, y los
    // ficheros antiguos (sin él) cargan.
    let host = Session {
        name: "docker-1".into(),
        host: "docker-1.interno".into(),
        username: "ana".into(),
        containers_sudo: true,
        ..Default::default()
    };
    let json = serde_json::to_value(&host).unwrap();
    assert_eq!(json["sudo_contenedores"], true);
    let old: Session = serde_json::from_str(r#"{"name": "viejo", "host": "h"}"#).unwrap();
    assert!(!old.containers_sudo);
    assert!(
        !serde_json::to_value(&old)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("sudo_contenedores")
    );
    // En una carpeta compartida ni se publica ni se acepta.
    let mut tree = Tree::default();
    let folder = tree.add_folder(None, "Equipo");
    tree.upsert_session(Some(folder), host);
    let Some(Node::Folder(mut shared)) = tree.find(folder).cloned() else {
        panic!("falta la carpeta");
    };
    crate::share::clean(&mut shared).unwrap();
    let Some(Node::Session(cleaned)) = shared.children.first() else {
        panic!("falta el equipo");
    };
    assert!(!cleaned.containers_sudo);
}
