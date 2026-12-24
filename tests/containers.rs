//! Contenedores contra un `sshd` real, con herramientas de pega: guiones
//! `docker`, `podman`, `kubectl` y `sudo` falsos en el `PATH` del usuario
//! del servidor, que contestan la salida grabada de las de verdad
//! (`tests/containers/`) y apuntan con qué argumentos se les llama. La
//! shell «dentro del contenedor» es una shell de verdad.
//!
//! Se omite si falta `sshd` o no se ejecuta como root.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{answers, find_program, is_root, prompter, start_sshd};
use godremote::containers::{
    self, Action, Engine, Event, Explorer, Inventory, Job, KubeScope, Query, RunState, Runner,
    Source,
};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{Credentials, Endpoint};
use godremote::terminal::{TermBackend, TermCmd, TermEvent, TerminalView};

/// Las salidas grabadas.
fn fixtures() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    [
        root.join("tests/containers"),
        root.join("../tests/containers"),
    ]
    .into_iter()
    .find(|dir| dir.join("docker-29-ps.jsonl").exists())
    .expect("carpeta tests/containers")
}

/// Escribe un guion ejecutable.
fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Las herramientas de pega. Cada una apunta en `log` su nombre y sus
/// argumentos, cada uno entre corchetes (`docker[ps][--all]`), y en `dir`
/// hay ficheros que cambian su conducta (`hostil`, `sudo-pide`,
/// `docker-es-podman`).
fn fake_tools(bin: &Path, dir: &Path, log: &Path) {
    let data = fixtures();
    let note = format!(
        // (Una sola escritura por línea: las herramientas se llaman a la vez.)
        "line=$(basename \"$0\"); for a in \"$@\"; do line=\"$line[$a]\"; done\n\
         printf '%s\\n' \"$line\" >> '{log}'\n",
        log = log.display()
    );
    script(
        &bin.join("docker"),
        &format!(
            "{note}\
             case \"$1\" in\n\
             --version) if [ -e '{dir}/docker-es-podman' ]; then echo 'podman version 4.9.3'; \
             else echo 'Docker version 29.9.3, build 5457199'; fi ;;\n\
             ps) all=no; for a in \"$@\"; do [ \"$a\" = --all ] && all=yes; done\n\
             if [ $all = yes ]; then cat '{data}/docker-29-ps.jsonl'; \
             else grep -E '\"State\":\"(running|paused)\"' '{data}/docker-29-ps.jsonl'; fi\n\
             if [ -e '{dir}/hostil' ]; then cat '{dir}/hostil'; fi ;;\n\
             start|stop|restart) if [ \"$2\" = 000000000000 ]; then \
             echo \"Error response from daemon: No such container: $2\" >&2; exit 1; fi\n\
             echo \"$2\" ;;\n\
             exec) FAKE_CONTAINER=\"$3\"; export FAKE_CONTAINER; shift 5; exec sh -c \"$1\" ;;\n\
             logs) for i in 1 2 3; do echo \"línea $i del registro\"; done\n\
             i=0; while [ $i -lt 300 ]; do i=$((i+1)); echo \"seguimos $i\"; sleep 0.2; done ;;\n\
             *) echo \"orden desconocida: $1\" >&2; exit 2 ;;\n\
             esac\n",
            dir = dir.display(),
            data = data.display()
        ),
    );
    script(
        &bin.join("podman"),
        &format!(
            "{note}\
             case \"$1\" in\n\
             --version) echo 'podman version 4.9.3' ;;\n\
             ps) cat '{data}/podman-4.9-ps.json' ;;\n\
             start|stop|restart) echo \"$2\" ;;\n\
             *) exit 2 ;;\n\
             esac\n",
            data = data.display()
        ),
    );
    script(
        &bin.join("kubectl"),
        &format!(
            "{note}\
             case \"$1 $2\" in\n\
             'config current-context') echo kind-pruebas ;;\n\
             'config view') printf tienda ;;\n\
             'get namespaces') printf 'default kube-system tienda' ;;\n\
             'get pods') cat '{data}/kubectl-pods.json' ;;\n\
             *) case \"$1\" in\n\
             exec) while [ $# -gt 0 ] && [ \"$1\" != -- ]; do shift; done; shift; exec \"$@\" ;;\n\
             logs) echo 'pod: línea 1'; i=0; while [ $i -lt 300 ]; do i=$((i+1)); \
             echo \"pod sigue $i\"; sleep 0.2; done ;;\n\
             *) exit 2 ;;\n\
             esac ;;\n\
             esac\n",
            data = data.display()
        ),
    );
    script(
        &bin.join("sudo"),
        &format!(
            "{note}\
             if [ -e '{dir}/sudo-pide' ]; then echo 'sudo: a password is required' >&2; exit 1; fi\n\
             [ \"$1\" = -n ] && shift\n\
             exec \"$@\"\n",
            dir = dir.display()
        ),
    );
}

/// Las líneas apuntadas desde la última vez (y las borra).
fn take_log(log: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    std::fs::write(log, "").unwrap();
    text.lines().map(str::to_string).collect()
}

/// Cómo acaba la espera de [`read_until`].
#[derive(Debug, PartialEq)]
enum Seen {
    Found,
    /// El terminal se cerró, con su error si lo hubo.
    Closed(Option<String>),
    TimedOut,
}

/// Lo que escribe un terminal hasta que aparece `want` (o se cierra, o se
/// acaba el tiempo), acumulado en `text`.
fn read_until(backend: &TermBackend, text: &mut String, want: &str, limit: Duration) -> Seen {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        match backend.events.recv_timeout(Duration::from_millis(100)) {
            Ok(TermEvent::Data(data)) => {
                text.push_str(&String::from_utf8_lossy(&data));
                if text.contains(want) {
                    return Seen::Found;
                }
            }
            Ok(TermEvent::Closed(error)) => return Seen::Closed(error),
            // La conexión por la que va, para «Otra consola aquí».
            Ok(TermEvent::Carrier(carrier)) if carrier.upgrade().is_some() => {
                text.push_str("[conexión]");
            }
            Ok(_) | Err(_) => {}
        }
    }
    Seen::TimedOut
}

/// Espera a que el terminal se cierre.
fn wait_closed(backend: &TermBackend, text: &mut String) -> Seen {
    read_until(backend, text, "\u{0}nunca", Duration::from_secs(20))
}

fn engine(inventory: &Inventory, engine: Engine) -> &containers::EngineList {
    inventory
        .engines
        .iter()
        .find(|list| list.engine == engine)
        .unwrap_or_else(|| panic!("falta {engine:?}: {inventory:#?}"))
}

#[test]
fn containers_are_listed_entered_and_followed_over_ssh() {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = dir.path().join("llamadas.log");
    fake_tools(&bin, dir.path(), &log);
    // SAFETY: único test de este binario, antes de crear hilos. (Para la
    // parte de «este equipo»: las herramientas de pega, las primeras.)
    unsafe {
        std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts"));
        let path = std::env::var("PATH").unwrap_or_default();
        std::env::set_var("PATH", format!("{}:{path}", bin.display()));
    }

    let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    // Las herramientas de pega, las primeras del PATH del usuario del
    // servidor (en este equipo hay un docker y un podman de verdad).
    let (_sshd, port, _sshd_log) = start_sshd(
        dir.path(),
        &authorized,
        &format!("SetEnv PATH={}:/usr/bin:/bin\n", bin.display()),
    );
    let user = String::from_utf8_lossy(
        &std::process::Command::new("id")
            .arg("-un")
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();
    let session = Session {
        name: "anfitrion".into(),
        host: "127.0.0.1".into(),
        port,
        username: user,
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        ..Default::default()
    };
    let endpoint = Endpoint::direct(session, Credentials::default());
    let rt = tokio::runtime::Runtime::new().unwrap();
    let ask = prompter(answers(true, &[]));
    let handle = rt
        .block_on(godremote::ssh::connect_endpoint(&endpoint, &ask, &|_| {}))
        .unwrap()
        .handle;
    let runner = Runner::Remote(handle.clone());
    let list = |query: &Query| rt.block_on(containers::inventory(&runner, query)).unwrap();

    // --- 1. Lo que corre, de cada herramienta ------------------------------
    let found = list(&Query::default());
    let docker = engine(&found, Engine::Docker);
    assert_eq!(docker.error, None);
    // Sin «ver también los parados»: en marcha y en pausa.
    let names: Vec<&str> = docker.containers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["gr-pausado", "gr-web"]);
    let podman = engine(&found, Engine::Podman);
    assert_eq!(podman.containers.len(), 5);
    let web = podman
        .containers
        .iter()
        .find(|c| c.name == "gr-web-f7")
        .unwrap();
    assert_eq!(web.ports, "127.0.0.1:18080->80/tcp, 0.0.0.0:18443->443/udp");
    let kube = found.kube.as_ref().expect("kubectl");
    assert_eq!(kube.context.as_deref(), Some("kind-pruebas"));
    assert_eq!(kube.context_namespace, "tienda");
    assert_eq!(kube.namespaces, ["default", "kube-system", "tienda"]);
    assert_eq!(kube.pods.len(), 5);
    assert_eq!(kube.error, None);
    let calls = take_log(&log);
    for expected in [
        "docker[--version]",
        "docker[ps][--no-trunc][--format][{{json .}}]",
        "podman[ps][--format][json]",
        "kubectl[config][current-context]",
        "kubectl[config][view][--minify][-o][jsonpath={..namespace}]",
        "kubectl[get][namespaces][-o][jsonpath={.items[*].metadata.name}][--request-timeout=20s]",
        "kubectl[get][pods][-o][json][--request-timeout=20s]",
    ] {
        assert!(
            calls.contains(&expected.to_string()),
            "falta {expected}: {calls:#?}"
        );
    }

    // --- 2. Los parados, otro espacio de nombres y todos ------------------
    let query = Query {
        all: true,
        scope: KubeScope::Namespace("kube-system".into()),
        sudo: false,
    };
    let found = list(&query);
    assert_eq!(engine(&found, Engine::Docker).containers.len(), 4);
    let calls = take_log(&log);
    assert!(calls.contains(&"docker[ps][--no-trunc][--format][{{json .}}][--all]".into()));
    assert!(calls.contains(&"podman[ps][--format][json][--all]".into()));
    assert!(
        calls.contains(
            &"kubectl[get][pods][-o][json][--request-timeout=20s][-n][kube-system]".into()
        ),
        "{calls:#?}"
    );
    list(&Query {
        scope: KubeScope::All,
        ..Default::default()
    });
    assert!(
        take_log(&log).contains(
            &"kubectl[get][pods][-o][json][--request-timeout=20s][--all-namespaces]".into()
        )
    );

    // --- 3. Arrancar, parar y reiniciar -------------------------------------
    let id = "cac2a7a2741fe72014f4c361f1ef3da584a0e90a9e8a837301697880a2a40451";
    for (action, verb) in [
        (Action::Stop, "stop"),
        (Action::Start, "start"),
        (Action::Restart, "restart"),
    ] {
        rt.block_on(containers::act(&runner, "docker", action, id, false))
            .unwrap();
        assert_eq!(take_log(&log), [format!("docker[{verb}][{id}]")]);
    }
    let error = rt
        .block_on(containers::act(
            &runner,
            "docker",
            Action::Stop,
            "000000000000",
            false,
        ))
        .unwrap_err();
    assert!(error.contains("No such container"), "{error}");
    // Un identificador que no es hexadecimal no llega al servidor.
    assert!(
        rt.block_on(containers::act(
            &runner,
            "docker",
            Action::Stop,
            "web; touch /tmp/x",
            false
        ))
        .is_err()
    );
    take_log(&log);

    // --- 4. Con sudo -n, y sudo que pide contraseña --------------------------
    let found = list(&Query {
        sudo: true,
        ..Default::default()
    });
    assert_eq!(engine(&found, Engine::Docker).containers.len(), 2);
    let calls = take_log(&log);
    assert!(
        calls.contains(&"sudo[-n][docker][ps][--no-trunc][--format][{{json .}}]".into()),
        "{calls:#?}"
    );
    assert!(calls.contains(&"sudo[-n][podman][ps][--format][json]".into()));
    // (kubectl va sin sudo.)
    assert!(!calls.iter().any(|c| c.starts_with("sudo[-n][kubectl]")));
    std::fs::write(dir.path().join("sudo-pide"), "").unwrap();
    let began = Instant::now();
    let found = list(&Query {
        sudo: true,
        ..Default::default()
    });
    let error = engine(&found, Engine::Docker).error.clone().unwrap();
    assert!(error.contains("sudo pide contraseña"), "{error}");
    assert!(engine(&found, Engine::Podman).error.is_some());
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "no debía esperar"
    );
    take_log(&log);

    // --- 5. Una shell dentro del contenedor ----------------------------------
    std::fs::remove_file(dir.path().join("sudo-pide")).unwrap();
    let open = |argv: Vec<String>, sudo: bool| {
        containers::spawn_remote_terminal(
            rt.handle(),
            Some(handle.clone()),
            endpoint.clone(),
            containers::remote_line(&argv, sudo).unwrap(),
            ask.clone(),
            100,
            30,
        )
    };
    let shell = open(containers::shell_argv("docker", id).unwrap(), false);
    let mut text = String::new();
    // (Lo que se teclea mientras conecta no llega a ninguna parte: se
    // espera a la shell.)
    assert_eq!(
        read_until(&shell, &mut text, "# ", Duration::from_secs(20)),
        Seen::Found,
        "{text}"
    );
    shell
        .cmd
        .send(TermCmd::Input(
            b"echo dentro-$FAKE_CONTAINER-$((6*7)) term-$TERM\r".to_vec(),
        ))
        .unwrap();
    let seen = read_until(
        &shell,
        &mut text,
        &format!("dentro-{id}-42 term-xterm-256color"),
        Duration::from_secs(20),
    );
    assert_eq!(seen, Seen::Found, "{text}");
    assert!(text.contains("[conexión]"), "{text}");
    // Con un tamaño propio.
    shell
        .cmd
        .send(TermCmd::Resize {
            cols: 120,
            rows: 40,
        })
        .unwrap();
    shell
        .cmd
        .send(TermCmd::Input(
            b"echo tam-$(stty size | tr ' ' x)\r".to_vec(),
        ))
        .unwrap();
    assert_eq!(
        read_until(&shell, &mut text, "tam-40x120", Duration::from_secs(20)),
        Seen::Found,
        "{text}"
    );
    shell.cmd.send(TermCmd::Input(b"exit\r".to_vec())).unwrap();
    assert_eq!(
        wait_closed(&shell, &mut text),
        Seen::Closed(None),
        "la shell debía terminar sin error: {text}"
    );
    // La orden llegó entera, con sus espacios y redirecciones.
    let calls = take_log(&log);
    assert!(
        calls.contains(&format!(
            "docker[exec][-it][{id}][sh][-c][if command -v bash >/dev/null 2>&1; then exec bash; \
             else exec sh; fi]"
        )),
        "{calls:#?}"
    );

    // --- 6. El registro, siguiéndolo ----------------------------------------
    let logs = open(containers::logs_argv("docker", id).unwrap(), false);
    let mut text = String::new();
    assert_eq!(
        read_until(&logs, &mut text, "seguimos 3", Duration::from_secs(20)),
        Seen::Found
    );
    assert!(text.contains("línea 1 del registro"), "{text}");
    // Llegan líneas nuevas: se sigue.
    assert_eq!(
        read_until(&logs, &mut text, "seguimos 6", Duration::from_secs(20)),
        Seen::Found
    );
    // Al cerrar la pestaña se corta.
    logs.cmd.send(TermCmd::Close).unwrap();
    assert_eq!(wait_closed(&logs, &mut text), Seen::Closed(None));
    assert!(take_log(&log).contains(&format!("docker[logs][-f][--tail][200][{id}]")));
    // Su pestaña sabe por qué conexión va, y por ella salen los enlaces que
    // escriba; pero otra consola no tiene sentido desde un registro, como
    // SFTP o la barra de información.
    for shell in [false, true] {
        let argv = containers::logs_argv("docker", id).unwrap();
        let mut view = TerminalView::new(open(argv, false));
        view.set_container(shell);
        let deadline = Instant::now() + Duration::from_secs(20);
        while view.carrier().is_none() {
            assert!(Instant::now() < deadline, "no conecta");
            view.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(view.ssh.is_none());
        assert_eq!(view.offers_console(), shell);
        assert_eq!(view.console_link().is_some(), shell);
    }

    // --- 7. Kubernetes: shell y registro de un contenedor de un pod --------
    let pod_shell = open(
        containers::kube_shell_argv("kubectl", "tienda", "web-7d4b9c8f6d-x2k9p", "nginx").unwrap(),
        false,
    );
    let mut text = String::new();
    assert_eq!(
        read_until(&pod_shell, &mut text, "# ", Duration::from_secs(20)),
        Seen::Found,
        "{text}"
    );
    pod_shell
        .cmd
        .send(TermCmd::Input(b"echo pod-$((40+2))-$TERM\r".to_vec()))
        .unwrap();
    assert_eq!(
        read_until(
            &pod_shell,
            &mut text,
            "pod-42-xterm\r",
            Duration::from_secs(20)
        ),
        Seen::Found,
        "{text}"
    );
    pod_shell.cmd.send(TermCmd::Close).unwrap();
    let pod_logs = open(
        containers::kube_logs_argv("kubectl", "tienda", "web-7d4b9c8f6d-x2k9p", "nginx").unwrap(),
        false,
    );
    let mut text = String::new();
    assert_eq!(
        read_until(&pod_logs, &mut text, "pod sigue 2", Duration::from_secs(20)),
        Seen::Found
    );
    pod_logs.cmd.send(TermCmd::Close).unwrap();
    let calls = take_log(&log);
    assert!(
        calls.iter().any(|c| c.starts_with(
            "kubectl[exec][-it][-n][tienda][web-7d4b9c8f6d-x2k9p][-c][nginx][--][sh][-c][TERM=xterm;"
        )),
        "{calls:#?}"
    );
    assert!(calls.contains(
        &"kubectl[logs][-f][--tail=200][-n][tienda][web-7d4b9c8f6d-x2k9p][-c][nginx]".into()
    ));

    // --- 8. Shell con sudo que pide contraseña: se dice y no se cuelga ------
    std::fs::write(dir.path().join("sudo-pide"), "").unwrap();
    let refused = open(containers::shell_argv("docker", id).unwrap(), true);
    let mut text = String::new();
    let began = Instant::now();
    assert_eq!(
        wait_closed(&refused, &mut text),
        Seen::Closed(None),
        "{text}"
    );
    assert!(text.contains("sudo: a password is required"), "{text}");
    assert!(began.elapsed() < Duration::from_secs(15));
    std::fs::remove_file(dir.path().join("sudo-pide")).unwrap();
    take_log(&log);

    // --- 9. Lo que contesta el servidor no se cuela en las órdenes ----------
    let trap = dir.path().join("TRAMPA");
    std::fs::write(
        dir.path().join("hostil"),
        format!(
            "{}\n{}\n",
            serde_json::json!({
                "ID": format!("cac2a7a2741f;touch {}", trap.display()),
                "Names": "id-hostil",
                "State": "running",
            }),
            serde_json::json!({
                "ID": "0123456789abcdef0123",
                "Names": format!("$(touch {})\u{1b}[2J", trap.display()),
                "Image": "x'\"`;|&",
                "State": "exited",
            })
        ),
    )
    .unwrap();
    let found = list(&Query::default());
    let docker = engine(&found, Engine::Docker);
    let hostile_id = docker
        .containers
        .iter()
        .find(|c| c.name == "id-hostil")
        .unwrap();
    assert!(!hostile_id.actionable());
    let hostile_name = docker
        .containers
        .iter()
        .find(|c| c.name.starts_with("$(touch"))
        .unwrap();
    assert_eq!(hostile_name.state, RunState::Exited);
    assert!(!hostile_name.name.contains('\u{1b}'));
    // Las acciones van por el identificador, que sí es válido.
    let id = hostile_name.id.clone().unwrap();
    rt.block_on(containers::act(
        &runner,
        "docker",
        Action::Start,
        &id,
        false,
    ))
    .unwrap();
    assert!(take_log(&log).contains(&format!("docker[start][{id}]")));
    assert!(!trap.exists(), "se ejecutó algo que venía del servidor");
    std::fs::remove_file(dir.path().join("hostil")).unwrap();

    // --- 10. «docker» que es Podman: no se enseña dos veces ------------------
    std::fs::write(dir.path().join("docker-es-podman"), "").unwrap();
    let found = list(&Query::default());
    assert!(
        found
            .engines
            .iter()
            .all(|list| list.engine != Engine::Docker)
    );
    assert!(
        found
            .engines
            .iter()
            .any(|list| list.engine == Engine::Podman)
    );
    std::fs::remove_file(dir.path().join("docker-es-podman")).unwrap();
    take_log(&log);

    // --- 11. El trabajo de fondo de la ventana, con conexión propia ---------
    let explorer = Explorer::start(
        rt.handle(),
        Source::Remote {
            shared: None,
            endpoint: Box::new(endpoint.clone()),
        },
        ask.clone(),
    );
    explorer.send(Job::Refresh(Query::default()));
    explorer.send(Job::Act {
        program: "podman".into(),
        action: Action::Restart,
        id: "8d5ceec2c9f4".into(),
        name: "gr-prueba-f7".into(),
        sudo: false,
    });
    let (mut connected, mut listed, mut acted) = (false, false, false);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !(listed && acted) {
        assert!(Instant::now() < deadline, "el trabajo de fondo no terminó");
        for event in explorer.poll() {
            match event {
                Event::Connected(_) => connected = true,
                Event::Listed(result) => {
                    let inventory = result.unwrap();
                    assert_eq!(inventory.engines.len(), 2);
                    listed = true;
                }
                Event::Acted { name, result, .. } => {
                    assert_eq!(name, "gr-prueba-f7");
                    result.unwrap();
                    acted = true;
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(connected);
    assert!(take_log(&log).contains(&"podman[restart][8d5ceec2c9f4]".into()));
    drop(explorer);

    // --- 12. Este equipo: las mismas herramientas, sin SSH ------------------
    let local = rt
        .block_on(containers::inventory(&Runner::Local, &Query::default()))
        .unwrap();
    assert_eq!(engine(&local, Engine::Docker).containers.len(), 2);
    assert_eq!(engine(&local, Engine::Podman).containers.len(), 5);
    assert_eq!(local.kube.as_ref().unwrap().pods.len(), 5);
    let line =
        containers::local_line(&containers::shell_argv("docker", "cac2a7a2741f").unwrap()).unwrap();
    let terminal =
        godremote::terminal::spawn_local_command(&line, std::sync::Arc::new(|| {}), 100, 30)
            .unwrap();
    let mut text = String::new();
    terminal
        .cmd
        .send(TermCmd::Input(
            b"echo local-$FAKE_CONTAINER-$((6*7))\r".to_vec(),
        ))
        .unwrap();
    assert_eq!(
        read_until(
            &terminal,
            &mut text,
            "local-cac2a7a2741f-42",
            Duration::from_secs(20)
        ),
        Seen::Found,
        "{text}"
    );
    terminal.cmd.send(TermCmd::Close).unwrap();
}
