//! GodRemote: gestor de conexiones remotas (SSH, SFTP, RDP).

pub mod activity;
pub mod agent;
pub mod backdrop;
pub mod backup;
pub mod bitwarden;
pub mod browser;
pub mod cast;
pub mod changed_key;
pub mod checks;
pub mod cmd_history;
pub mod connect_all;
pub mod console;
pub mod containers;
pub mod crash;
pub mod credentials;
pub mod damaged;
pub mod dashboard;
pub mod desktop;
pub mod diagnostics;
pub mod fleet;
pub mod fleet_groups;
pub mod fonts;
#[cfg(feature = "ftp")]
pub mod ftp;
pub mod greeting;
pub mod highlight;
pub mod i18n;
pub mod import;
pub mod inventory;
pub mod keepalive;
pub mod keepass;
pub mod keymap;
pub mod keys;
pub mod known_hosts;
pub mod launch;
pub mod links;
pub mod macros;
pub mod mask;
pub mod menu_layout;
pub mod model;
pub mod monitor;
pub mod net_profile;
pub mod old_algorithms;
pub mod os_unlock;
pub mod palette;
pub mod paths;
pub mod proxy;
pub mod rdp;
#[cfg(feature = "rdp-integrado")]
pub mod rdp_client;
pub mod recents;
pub mod remote_edit;
pub mod render;
pub mod running;
pub mod serial;
pub mod session_log;
pub mod sftp;
pub mod share;
pub mod shell_marks;
pub mod shells;
pub mod ssh;
pub mod sync;
pub mod system_notice;
pub mod system_theme;
pub mod tags;
pub mod telnet;
pub mod temporary;
pub mod terminal;
pub mod theme;
pub mod tmux;
pub mod totp;
pub mod tree_look;
pub mod triggers;
pub mod trust;
pub mod tunnel_manager;
pub mod tunnels;
pub mod ui;
pub mod update_check;
#[cfg_attr(not(feature = "aviso-versiones"), path = "updater/none.rs")]
pub mod updater;
pub mod vault;
pub mod views;
pub mod vnc;
pub mod whats_new;
pub mod wol;
pub mod workspaces;
pub mod x11;
pub mod xhost;
pub mod xserver;

/// `true` si esta compilación incluye el cliente RDP integrado.
pub const HAS_EMBEDDED_RDP: bool = cfg!(feature = "rdp-integrado");

/// `true` si esta compilación sabe conectarse por FTP y FTPS (la edición
/// «SSH reforzada» no lleva TLS ni FTP).
pub const HAS_FTP: bool = cfg!(feature = "ftp");

/// `true` si esta compilación puede hablar los algoritmos SSH antiguos con
/// los equipos que los tengan permitidos (la edición «SSH reforzada», no:
/// véase [`old_algorithms`]).
pub const HAS_OLD_ALGORITHMS: bool = cfg!(feature = "algoritmos-antiguos");

/// Versión de la librería SSH (russh) con la que se ha compilado.
pub const RUSSH_VERSION: &str = env!("GODREMOTE_RUSSH_VERSION");

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    /// Raíz del repositorio, se compile la edición que se compile.
    fn root() -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        if dir.join("reforzado").is_dir() {
            dir.to_path_buf()
        } else {
            dir.parent().expect("carpeta del repositorio").to_path_buf()
        }
    }

    /// Dependencias de un manifiesto: nombre → especificación.
    fn dependencies(manifest: &str) -> BTreeMap<String, String> {
        section(manifest, "[dependencies]")
    }

    /// Las dependencias de una sección del manifiesto, con su especificación.
    fn section(manifest: &str, header: &str) -> BTreeMap<String, String> {
        let section = manifest
            .split(header)
            .nth(1)
            .unwrap_or_else(|| panic!("sección {header}"));
        section
            .lines()
            .take_while(|l| !l.starts_with('['))
            .filter(|l| !l.trim_start().starts_with('#'))
            .filter_map(|l| l.split_once('='))
            .map(|(name, spec)| (name.trim().to_string(), spec.trim().to_string()))
            .collect()
    }

    fn version(manifest: &str) -> &str {
        manifest
            .lines()
            .find_map(|l| l.strip_prefix("version = "))
            .expect("versión")
    }

    /// La edición «SSH reforzada» tiene su propio manifiesto: debe llevar las
    /// mismas dependencias que la completa, salvo las del RDP integrado.
    #[test]
    fn editions_share_dependencies() {
        let root = root();
        let full = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
        let hardened = std::fs::read_to_string(root.join("reforzado/Cargo.toml")).unwrap();
        assert_eq!(version(&full), version(&hardened), "versiones distintas");

        let mut expected = dependencies(&full);
        // Las opcionales son las del RDP integrado.
        expected.retain(|_, spec| !spec.contains("optional = true"));
        assert_eq!(
            dependencies(&hardened),
            expected,
            "reforzado/Cargo.toml no coincide con Cargo.toml"
        );

        // También las que solo se usan en Windows o en macOS.
        for system in [
            "[target.'cfg(windows)'.dependencies]",
            "[target.'cfg(target_os = \"macos\")'.dependencies]",
        ] {
            assert_eq!(
                section(&hardened, system),
                section(&full, system),
                "las dependencias de {system} no coinciden"
            );
            assert!(!section(&full, system).is_empty(), "falta {system}");
        }

        // Y su Cargo.lock no arrastra nada del RDP integrado.
        let lock = std::fs::read_to_string(root.join("reforzado/Cargo.lock")).unwrap();
        for name in ["ironrdp", "sspi", "picky"] {
            assert!(
                !lock.contains(&format!("name = \"{name}")),
                "reforzado/Cargo.lock incluye {name}"
            );
        }
    }

    #[test]
    fn build_reports_the_ssh_library_version() {
        let parts: Vec<&str> = super::RUSSH_VERSION.split('.').collect();
        assert_eq!(parts.len(), 3, "{}", super::RUSSH_VERSION);
        assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()));
        if !super::HAS_EMBEDDED_RDP {
            // La razón de ser de la edición sin RDP integrado.
            let patch: u32 = parts[2].parse().unwrap();
            assert!(
                (parts[0], parts[1]) != ("0", "65") || patch >= 4,
                "se esperaba russh 0.65.4 o posterior, no {}",
                super::RUSSH_VERSION
            );
        }
    }
}
