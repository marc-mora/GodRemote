//! Lo que no queda en este equipo de una conexión temporal, con la aplicación
//! entera funcionando sin ventana, un `sshd` de verdad y un navegador y un
//! `docker` de mentira: por dónde se ha navegado y los ficheros que se ha
//! querido vigilar.
//!
//! Se omite si falta `sshd` o no se ejecuta como root.
#![cfg(unix)]

#[path = "common/app.rs"]
mod app;
mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use app::{Screen, fill_profile, folder};
use common::{find_program, is_root, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::Tree;

/// Lo que enseña el campo vacío de la conexión rápida.
const QUICK: &str = "usuario@host[:puerto]";
const PORT: &str = "0.0.0.0:8080->80/tcp";

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(path, PermissionsExt::from_mode(0o755)).unwrap();
}

/// Las carpetas y los ficheros que hay en la de los perfiles.
fn profiles(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir.join("perfil/navegador"));
    let entries = entries.into_iter().flatten().flatten();
    entries
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Los navegadores que se han abierto, por su número de proceso.
fn opened(dir: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join("abiertos")).unwrap_or_default();
    text.lines().map(str::to_string).collect()
}

fn alive(pid: &str) -> bool {
    // (Uno que ha terminado y nadie ha recogido no cuenta.)
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z "))
}

fn write(s: &mut Screen, text: &str) {
    s.frame_with(|i| i.events.push(egui::Event::Text(text.to_string())));
    s.settle();
}

#[test]
fn nothing_is_left_of_a_temporary_connection() {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let ssh = dir.join("sshd");
    let bin = dir.join("bin");
    std::fs::create_dir(&ssh).unwrap();
    std::fs::create_dir(&bin).unwrap();
    let key = keys::generate(&ssh, "id", KeyAlgorithm::Ed25519, "prueba", None).unwrap();
    let authorized = ssh.join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let config = format!(
        "SetEnv PATH={}:/usr/bin:/bin\nSubsystem sftp internal-sftp -d {}",
        bin.display(),
        folder(dir, "servidor", &["uno.txt"]).display()
    );
    let (_sshd, port, _log) = start_sshd(&ssh, &authorized, &config);
    let host_key = std::fs::read_to_string(ssh.join("host_key.pub")).unwrap();
    let host_key: Vec<&str> = host_key.split_whitespace().take(2).collect();
    let known = format!("[127.0.0.1]:{port} {}\n", host_key.join(" "));
    std::fs::write(dir.join("known_hosts"), known).unwrap();
    script(
        &bin.join("docker"),
        &format!(
            "case \"$1\" in --version) echo 'Docker version 29.9.3, build 5457199' ;;\n\
             ps) echo '{{\"ID\":\"12d9e3943d39\",\"Image\":\"nginx\",\"Names\":\"la-web\",\
             \"State\":\"running\",\"Status\":\"Up 2 hours\",\"Ports\":\"{PORT}\"}}' ;; esac\n"
        ),
    );
    // El navegador apunta por dónde ha pasado y sigue abierto hasta que se
    // cierra su ventana.
    let browser = bin.join("navegador");
    script(
        &browser,
        &format!(
            "for a in \"$@\"; do case \"$a\" in --user-data-dir=*) p=${{a#*=}} ;; esac; done\n\
             mkdir -p \"$p/Default\"; echo visitas > \"$p/Default/History\"\n\
             echo $$ >> '{dir}/abiertos'\n\
             while [ ! -e '{dir}/cerrar' ]; do sleep 0.05; done\n",
            dir = dir.display()
        ),
    );
    fill_profile(dir, &Tree::default());
    let settings = dir.join("perfil/settings.json");
    let text = std::fs::read_to_string(&settings).unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
    json["navegador"] = serde_json::json!({ "programa": browser });
    json["confirmar_cierre"] = false.into();
    std::fs::write(&settings, json.to_string()).unwrap();
    // El perfil de un equipo guardado, que no se toca nunca.
    let saved = uuid::Uuid::new_v4().to_string();
    let history = dir.join("perfil/navegador").join(&saved).join("History");
    std::fs::create_dir_all(history.parent().unwrap()).unwrap();
    std::fs::write(&history, "lo de siempre").unwrap();

    let mut s = Screen::open(dir);
    s.click(QUICK);
    write(&mut s, &format!("root@127.0.0.1:{port}"));
    s.click("⌛ Conexión temporal (no se guarda)…");
    s.click("Clave privada");
    s.click("~/.ssh/id_ed25519");
    write(&mut s, &key.path.display().to_string());
    s.click("Conectar");
    // (Con el último botón, los demás ya están en su sitio.)
    s.wait("la conexión", |s| s.sees("⬆ Elevar a root"));

    // Hasta que se abre el enésimo navegador, y su perfil con él.
    let wait_opened = |s: &mut Screen, count: usize| {
        s.wait("el navegador", |_| opened(dir).len() == count);
        let found = profiles(dir);
        assert!(
            found.iter().any(|name| name.starts_with("temporal-")),
            "{found:?}"
        );
        opened(dir).pop().unwrap()
    };
    let nothing_left = || profiles(dir) == [saved.clone()];

    // El que se abre desde la pestaña se va con ella.
    s.click("🌐 Navegador");
    let first = wait_opened(&mut s, 1);

    // Un fichero suyo no se puede vigilar: no habría con qué volver a
    // conectar, y apuntarlo dejaría dónde se ha estado.
    s.click("📂 SFTP");
    s.wait("la carpeta", |s| s.sees("uno.txt"));
    s.right_click("📄 uno.txt");
    s.click("👁 Vigilar los cambios…");
    s.wait("el aviso", |s| s.sees("ficheros de un equipo guardado"));
    assert!(!s.sees("Ficheros vigilados"), "{:?}", s.all_texts());
    assert!(!dir.join("perfil/vigilados.json").exists());
    s.right_click("⌛ 📂 root@127.0.0.1");
    s.click("Cerrar");
    assert!(alive(&first), "queda la otra pestaña");

    s.click("🛠 Herramientas");
    s.click("🐳 Contenedores…");
    s.wait("los contenedores", |s| s.sees(PORT));
    // (Con el teclado: la ventana tapa la fila de las pestañas.)
    let close = egui::Modifiers::CTRL | egui::Modifiers::SHIFT;
    s.key(egui::Key::W, close | egui::Modifiers::COMMAND);
    s.wait("que no quede nada", |_| nothing_left());
    assert!(!alive(&first));

    // La ventana de los contenedores sigue abierta y con conexión: el que se
    // abre desde ella no tiene pestaña que lo borre, y se va al cerrarlo.
    s.click(PORT);
    wait_opened(&mut s, 2);
    std::fs::write(dir.join("cerrar"), "").unwrap();
    s.wait("que no quede nada", |_| nothing_left());
    std::fs::remove_file(dir.join("cerrar")).unwrap();

    // Y al salir sin que se haya pedido cerrar la ventana, como hace macOS
    // con «Salir de GodRemote» (⌘Q).
    s.click(PORT);
    let last = wait_opened(&mut s, 3);
    eframe::App::on_exit(&mut s.app, None);
    assert!(nothing_left(), "{:?}", profiles(dir));
    assert!(!alive(&last));
    assert_eq!(std::fs::read_to_string(&history).unwrap(), "lo de siempre");
}
