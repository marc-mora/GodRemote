//! Un vsftpd de usar y tirar para las pruebas de FTP (el explorador, el
//! diagnóstico, los espacios de trabajo): su propia configuración en una
//! carpeta temporal y un puerto libre, con FTPS explícito o implícito (un
//! certificado autofirmado generado aquí y `require_ssl_reuse`, que obliga
//! a reanudar la sesión TLS en los canales de datos) o FTP sin cifrar (con
//! la entrada anónima).
//!
//! vsftpd necesita root, y se entra como root con un servicio PAM propio
//! (`/etc/pam.d/godremote-ftp-test-<pid>`, uno por proceso para que dos
//! baterías a la vez no se pisen; se crea y se borra aquí) que comprueba la
//! contraseña de prueba. El servidor es esta misma máquina: lo remoto se
//! comprueba en el disco.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use godremote::model::{FtpOptions, FtpSecurity, Protocol, Session};

use super::{Killed, find_program, free_port, is_root, wait_port};

pub const USER: &str = "root";
pub const PASSWORD: &str = "contraseña de prueba";

/// El servicio PAM de este proceso.
fn pam_service() -> String {
    format!("godremote-ftp-test-{}", std::process::id())
}

/// El servicio PAM de las pruebas: acepta a `root` con [`PASSWORD`].
pub struct PamService(PathBuf);

impl PamService {
    fn install(dir: &Path) -> Self {
        let check = dir.join("comprobar.sh");
        std::fs::write(
            &check,
            format!(
                "#!/bin/sh\npw=$(cat | tr -d '\\000')\n[ \"$PAM_USER\" = \"{USER}\" ] && [ \"$pw\" = \"{PASSWORD}\" ]\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&check, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = PathBuf::from("/etc/pam.d").join(pam_service());
        let module = Path::new("/lib/x86_64-linux-gnu/security/pam_exec.so").exists()
            || Path::new("/usr/lib/x86_64-linux-gnu/security/pam_exec.so").exists()
            || Path::new("/lib/security/pam_exec.so").exists();
        let auth = if module {
            format!(
                "auth required pam_exec.so type=auth expose_authtok quiet {}\nauth optional pam_permit.so\n",
                check.display()
            )
        } else {
            eprintln!("(sin pam_exec: la contraseña no se comprueba)");
            "auth required pam_permit.so\n".to_string()
        };
        std::fs::write(
            &path,
            format!("{auth}account required pam_permit.so\nsession required pam_permit.so\n"),
        )
        .unwrap();
        Self(path)
    }
}

impl Drop for PamService {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Explicit,
    Implicit,
    Plain,
}

/// Un vsftpd en marcha.
pub struct Server {
    _child: Killed,
    pub port: u16,
    pub log: PathBuf,
}

/// Un certificado autofirmado (`<name>.pem` y `<name>.key` en `dir`).
pub fn generate_certificate(dir: &Path, name: &str) -> bool {
    std::process::Command::new("openssl")
        .args([
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
        ])
        .args(["-subj", "/CN=servidor-de-pruebas"])
        .arg("-keyout")
        .arg(dir.join(format!("{name}.key")))
        .arg("-out")
        .arg(dir.join(format!("{name}.pem")))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Un vsftpd con su carpeta: lo que sirve y su configuración.
pub struct Ftpd {
    pub dir: tempfile::TempDir,
    /// Carpeta en la que entra el usuario.
    pub root: PathBuf,
    pub mode: Mode,
    pub server: Option<Server>,
    _pam: PamService,
}

impl Ftpd {
    /// `None` (y la prueba se omite) si no se puede arrancar un vsftpd: falta
    /// vsftpd (u openssl, para FTPS) o no se ejecuta como root.
    pub fn start(mode: Mode) -> Option<Self> {
        if find_program("vsftpd").is_none() || !is_root() {
            eprintln!("OMITIDA: hace falta vsftpd y ejecutar como root");
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        if mode != Mode::Plain && !generate_certificate(dir.path(), "cert") {
            eprintln!("OMITIDA: hace falta openssl para el certificado de FTPS");
            return None;
        }
        let root = dir.path().join("raiz");
        std::fs::create_dir_all(&root).unwrap();
        let pam = PamService::install(dir.path());
        let mut ftpd = Self {
            dir,
            root,
            mode,
            server: None,
            _pam: pam,
        };
        ftpd.launch(free_port(), "cert");
        Some(ftpd)
    }

    /// Arranca vsftpd en `port` con el certificado `cert`.
    pub fn launch(&mut self, port: u16, cert: &str) {
        self.server = None;
        let dir = self.dir.path();
        let empty = dir.join("vacia");
        std::fs::create_dir_all(&empty).unwrap();
        let anon = dir.join("anonimo");
        std::fs::create_dir_all(&anon).unwrap();
        std::fs::write(anon.join("LEEME.txt"), "público\n").unwrap();
        std::fs::set_permissions(&anon, std::fs::Permissions::from_mode(0o755)).unwrap();
        let log = dir.join(format!("vsftpd-{port}-{cert}.log"));
        let mut config = format!(
            "listen=YES\nlisten_address=127.0.0.1\nlisten_port={port}\nbackground=NO\n\
             local_enable=YES\nwrite_enable=YES\nlocal_umask=022\nchmod_enable=YES\n\
             local_root={root}\npam_service_name={pam}\nsecure_chroot_dir={empty}\n\
             seccomp_sandbox=NO\nisolate=NO\nisolate_network=NO\nmdtm_write=YES\n\
             vsftpd_log_file={log}\nlog_ftp_protocol=YES\nxferlog_enable=YES\n\
             dual_log_enable=YES\nuserlist_enable=NO\ntcp_wrappers=NO\n",
            root = self.root.display(),
            pam = pam_service(),
            empty = empty.display(),
            log = log.display(),
        );
        match self.mode {
            Mode::Plain => config.push_str(&format!(
                "anonymous_enable=YES\nno_anon_password=YES\nanon_root={}\n",
                anon.display()
            )),
            Mode::Explicit | Mode::Implicit => {
                config.push_str(&format!(
                    "anonymous_enable=NO\nssl_enable=YES\nrsa_cert_file={dir}/{cert}.pem\n\
                     rsa_private_key_file={dir}/{cert}.key\nforce_local_logins_ssl=YES\n\
                     force_local_data_ssl=YES\nrequire_ssl_reuse=YES\nssl_ciphers=HIGH\n",
                    dir = dir.display()
                ));
                if self.mode == Mode::Implicit {
                    config.push_str("implicit_ssl=YES\n");
                }
            }
        }
        let conf = dir.join(format!("vsftpd-{port}.conf"));
        std::fs::write(&conf, config).unwrap();
        let stderr = std::fs::File::create(dir.join(format!("vsftpd-{port}.err"))).unwrap();
        let child = std::process::Command::new(find_program("vsftpd").unwrap())
            .arg(&conf)
            .stdout(std::process::Stdio::null())
            .stderr(stderr)
            .spawn()
            .unwrap();
        let child = Killed(child);
        wait_port(port);
        self.server = Some(Server {
            _child: child,
            port,
            log,
        });
    }

    pub fn port(&self) -> u16 {
        self.server.as_ref().unwrap().port
    }

    /// Un equipo FTP para este servidor, que entra como [`USER`].
    pub fn session(&self) -> Session {
        Session {
            name: "ftp".into(),
            protocol: Protocol::Ftp,
            host: "127.0.0.1".into(),
            port: self.port(),
            username: USER.into(),
            ftp: FtpOptions {
                security: match self.mode {
                    Mode::Explicit => FtpSecurity::Explicit,
                    Mode::Implicit => FtpSecurity::Implicit,
                    Mode::Plain => FtpSecurity::Plain,
                },
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// El registro del servidor (con las órdenes, `log_ftp_protocol`).
    pub fn server_log(&self) -> String {
        std::fs::read_to_string(&self.server.as_ref().unwrap().log).unwrap_or_default()
    }
}
