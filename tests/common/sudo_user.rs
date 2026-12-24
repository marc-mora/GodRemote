//! Un usuario de usar y tirar, para entrar en un servidor de pruebas con alguien
//! que no es root y al que se le da, o no, derecho a usar sudo.
#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use godremote::sftp::sudo;

use crate::common::find_program;

/// Su contraseña, que es la que pide sudo.
pub const PASSWORD: &str = "clave-de-sudo-de-prueba";

/// El `sftp-server` de OpenSSH de este equipo.
pub fn sftp_server() -> Option<&'static str> {
    sudo::SERVERS
        .iter()
        .copied()
        .find(|path| Path::new(path).exists())
}

/// Un usuario de usar y tirar con, o sin, derecho a usar sudo sin contraseña.
pub struct TestUser {
    pub name: String,
    pub home: PathBuf,
}

impl TestUser {
    pub fn create(prefix: &str) -> Option<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::SeqCst);
        // (Uno por prueba: el servidor tarda un poco en soltar al anterior.)
        let name = &format!("{prefix}{}x{next}", std::process::id());
        let useradd = find_program("useradd")?;
        let home = PathBuf::from(format!("/home/{name}"));
        let ok = std::process::Command::new(useradd)
            .args(["-m", "-s", "/bin/sh", name])
            .status()
            .ok()?
            .success();
        if !ok {
            return None;
        }
        // La contraseña del usuario es la que pide sudo.
        let mut child = std::process::Command::new("chpasswd")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .ok()?;
        {
            use std::io::Write;
            let stdin = child.stdin.as_mut()?;
            stdin
                .write_all(format!("{name}:{PASSWORD}\n").as_bytes())
                .ok()?;
        }
        child.wait().ok()?;
        Some(Self {
            name: name.to_string(),
            home,
        })
    }

    fn sudoers(&self) -> PathBuf {
        PathBuf::from(format!("/etc/sudoers.d/{}", self.name))
    }

    /// Le da derecho a sudo: con o sin contraseña.
    pub fn allow_sudo(&self, password: bool) {
        self.sudo_rules(&[if password {
            "ALL=(ALL:ALL) ALL"
        } else {
            "ALL=(ALL:ALL) NOPASSWD: ALL"
        }]);
    }

    /// Le da derecho a lo que digan esas reglas, y a nada más. Van sin su
    /// nombre delante; si dos dicen algo de una orden, vale la última.
    pub fn sudo_rules(&self, rules: &[&str]) {
        let rules = rules.iter().map(|rule| format!("{} {rule}\n", self.name));
        let path = self.sudoers();
        std::fs::write(&path, rules.collect::<String>()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o440)).unwrap();
    }

    pub fn deny_sudo(&self) {
        let _ = std::fs::remove_file(self.sudoers());
    }
}

impl Drop for TestUser {
    fn drop(&mut self) {
        self.deny_sudo();
        if let Some(userdel) = find_program("userdel") {
            // (`-f`: al terminar la prueba, el servidor puede estar cerrando
            // todavía su sesión.)
            let _ = std::process::Command::new(userdel)
                .args(["-r", "-f", &self.name])
                .status();
        }
    }
}
