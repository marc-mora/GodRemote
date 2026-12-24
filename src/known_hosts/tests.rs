use russh::keys::HashAlg;

use super::*;

// Claves de usar y tirar, hechas para estas pruebas.
const OLD: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIN7/Pgds8jDoZORXg1NgAUwq2ommDqgoYeNGlh3kwqQa";
const NEW: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICWRsR4AAHbqMIM8jRfMWwC6rrC5LsaHTWSYFM8k+nyl";
const OLD_ECDSA: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBLIuMvgyjNJZL3X366Ygl6xZjspZW5XO7eLdsXKhTstrNl7aVK4hn3tMKSzTbVnzPOlJBiz9gcoj437WiB44cVo=";
const NEW_ECDSA: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBOZnFva5FIC3Iv0aXaqK5X4O9T7o46GUqVwFLuc53mcKf1vZmh6nnlgeuMo1RqnluuyCECvRS+bipy8OAW8o6Kk=";
const OLD_RSA: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABgQCiuS7fpjQJMNm5t6mgJsF+EyoQNhyk3AclDpGdcnOQv2qfCwR7hcNOD7n2pG3D+TGGbmo0RpHWfV3bWvOJvFsTrvzUmSCDAeMyC6DPdc5+Ub8WhEhVJrES7fNziwYAl6QLyMN6Z/CoGYS9VoAcNseHDIxo/xpXMS4NupF+L9vETS2CoV3Ynng2UTAXtOION0xfJjltjVKgHAQ6cORJiuQ7l1LizL6XwwpzZbsr6u7FQDDaIEAmoTuOkKg/QfcKDCzsqRbdICpZFDJhvFJLoDal7pPWE56mmEAv0clyPHki7uPzbl/2V7dublu5qD2tJpSGISLGjPU6H2C/hr2KiEJxwE1SmEyh/0mW+nH1slwD2YB4Ty6gHHygTur6rE+oVIKq0LOlAO6iZQf/bKcsF/lo2v4hLMk8nHGjuWxmgbcn8FumOwNWnFmULXkgvu4h4WteFlcEEYxkqHnbiEpIGK4neFywWAwgF1VgDNzjzwmAV87xeVHqkWcp2W/PK1sDGk0=";

fn key(text: &str) -> PublicKey {
    PublicKey::from_openssh(text).unwrap()
}

/// El fichero después de cambiar la clave de `host:port` por la nueva.
fn after(content: &str, host: &str, port: u16) -> String {
    let (kind, blob) = NEW.split_once(' ').unwrap();
    let out = replaced(
        content.as_bytes(),
        &written_host(host, port),
        &key(NEW),
        kind,
        blob,
    );
    String::from_utf8(out).unwrap()
}

/// Un fichero en una carpeta suya.
struct File {
    dir: PathBuf,
    path: PathBuf,
}

impl File {
    fn new(content: &[u8]) -> Self {
        let dir = std::env::temp_dir().join(format!("gr-known-hosts-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("known_hosts");
        std::fs::write(&path, content).unwrap();
        Self { dir, path }
    }

    fn status(&self, host: &str, port: u16, text: &str) -> Status {
        check(&self.path, host, port, &key(text)).unwrap()
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.path).unwrap()
    }

    /// Lo que hay en la carpeta, por orden.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn status(content: &str, host: &str, port: u16) -> Status {
    File::new(content.as_bytes()).status(host, port, NEW)
}

/// Un nombre con hash, como los que escribe `ssh` con `HashKnownHosts`.
fn hashed(host: &str) -> String {
    let base64 = &base64::engine::general_purpose::STANDARD;
    let salt = [7u8; 20];
    let mac = Hmac::<sha1::Sha1>::new_from_slice(&salt)
        .unwrap()
        .chain_update(host);
    format!(
        "|1|{}|{}",
        base64.encode(salt),
        base64.encode(mac.finalize().into_bytes())
    )
}

/// Las mismas formas que se han probado con el `ssh` del sistema, con lo que
/// contesta él (véase también `tests/changed_key.rs`).
#[test]
fn known_hosts_is_read_as_ssh_does() {
    let changed = || Status::Changed(vec![key(OLD)]);
    let cases: Vec<(String, Status)> = vec![
        // Lo de siempre.
        (String::new(), Status::Unknown),
        (format!("web1 {NEW}\n"), Status::Known),
        (format!("web1 {OLD}\n"), changed()),
        (format!("otro {OLD}\n"), Status::Unknown),
        (format!("[web1]:2222 {OLD}\n"), Status::Unknown),
        // Con una que valga basta, esté donde esté.
        (format!("web1 {OLD}\nweb1 {NEW}\n"), Status::Known),
        (format!("web1 {NEW}\nweb1 {OLD}\n"), Status::Known),
        (format!("web1 {OLD_RSA}\nweb1 {NEW}\n"), Status::Known),
        // Cómo está escrito no importa.
        (format!("  web1\t{NEW} con comentario\r\n"), Status::Known),
        (format!("web1 {NEW}"), Status::Known),
        (format!("WEB1 {OLD}\n"), changed()),
        (format!("# web1 {NEW}\n\n"), Status::Unknown),
        // Varios nombres, comodines y los que quita `!`.
        (format!("db1,web1,10.0.0.5 {OLD}\n"), changed()),
        (format!("web? {OLD}\n"), changed()),
        (format!("*,!web1 {OLD}\n"), Status::Unknown),
        (format!("!web1,* {NEW}\n"), Status::Unknown),
        // Con hash, que tiene que ir solo.
        (format!("{} {OLD}\n", hashed("web1")), changed()),
        (format!("{} {OLD}\n", hashed("db1")), Status::Unknown),
        (format!("db1,{} {NEW}\n", hashed("web1")), Status::Unknown),
        (format!("{},web1 {NEW}\n", hashed("web1")), Status::Unknown),
        // Las marcas: una revocada no vale aunque también esté guardada, y la
        // de una autoridad no es la clave de un equipo.
        (
            format!("@revoked web1 {NEW}\nweb1 {NEW}\n"),
            Status::Revoked,
        ),
        (format!("web1 {NEW}\n@revoked\t*\t{NEW}\n"), Status::Revoked),
        (format!("@revoked otro {NEW}\nweb1 {NEW}\n"), Status::Known),
        (format!("@revoked web1 {OLD}\n"), Status::Unknown),
        (format!("@cert-authority web1 {OLD}\n"), Status::Unknown),
        // Lo que no se entiende se salta.
        (
            format!("web1 ssh-ed25519 AAAA\nweb1 {NEW}\n"),
            Status::Known,
        ),
        ("web1 ssh-ed25519 AAAA\nweb1\n".into(), Status::Unknown),
        // Con claves de varios tipos cuenta la del mismo, y si no hay ninguna,
        // todas.
        (format!("web1 {OLD_RSA}\nweb1 {OLD}\n"), changed()),
        (
            format!("web1 {OLD_RSA}\nweb1 {OLD_ECDSA}\n"),
            Status::Changed(vec![key(OLD_RSA), key(OLD_ECDSA)]),
        ),
        // La misma dos veces se enseña una.
        (format!("web1 {OLD}\nweb1,db1 {OLD}\n"), changed()),
    ];
    for (content, expected) in cases {
        assert_eq!(status(&content, "web1", 22), expected, "{content}");
    }
    // Con otro puerto, entre corchetes; el nombre, en minúsculas.
    let content = format!("[web1]:2222 {OLD}\n");
    assert_eq!(status(&content, " Web1 ", 2222), changed());
    // Bytes que no son texto, en otras líneas.
    let mut content = b"# \xff\xfe\n".to_vec();
    content.extend_from_slice(format!("web1 {OLD}\n").as_bytes());
    assert_eq!(File::new(&content).status("web1", 22, NEW), changed());
}

#[test]
fn a_missing_file_knows_nobody_but_an_unreadable_one_is_an_error() {
    let file = File::new(b"");
    let missing = file.dir.join("no-existe");
    assert_eq!(
        check(&missing, "web1", 22, &key(NEW)).unwrap(),
        Status::Unknown
    );
    // (Una carpeta no se puede leer como un fichero.)
    assert!(check(&file.dir, "web1", 22, &key(NEW)).is_err());
}

#[test]
fn only_what_that_server_had_changes() {
    let content = format!(
        "# mis equipos\n\
         db1 {OLD}\n\
         \n\
         \t web1 \t{OLD}  puesta en enero \n\
         web1 {OLD_RSA} la otra\n\
         [web1]:2222 {OLD}\n\
         @revoked web1 {OLD}\n\
         @cert-authority web1 {OLD}\n\
         {} {OLD}\n\
         esto no es nada\n\
         web10 {OLD}",
        hashed("db2"),
    );
    // Se quita la otra que tenía y, en la suya, ni un byte más que la clave:
    // ni el comentario, ni los espacios, ni las líneas de los demás (que la
    // última no tenga salto incluido).
    let expected = content
        .replacen(
            &format!("\t web1 \t{OLD}  puesta"),
            &format!("\t web1 \t{NEW}  puesta"),
            1,
        )
        .replacen(&format!("web1 {OLD_RSA} la otra\n"), "", 1);
    assert_ne!(expected, content);
    assert_eq!(after(&content, "web1", 22), expected);
    // El de otro puerto es otro servidor.
    let expected = content.replace(&format!("[web1]:2222 {OLD}"), &format!("[web1]:2222 {NEW}"));
    assert_eq!(after(&content, "web1", 2222), expected);
}

#[test]
fn the_shape_of_the_line_is_kept() {
    let hash = hashed("web1");
    for (before, expected) in [
        // Con hash, sigue sin decir de quién es.
        (format!("{hash} {OLD}\n"), format!("{hash} {NEW}\n")),
        (
            format!("Web1 {OLD} nota\r\n"),
            format!("Web1 {NEW} nota\r\n"),
        ),
        (format!("web1 {OLD}"), format!("web1 {NEW}")),
        // Un nombre repetido, o uno más que solo excluye, no la hacen de
        // nadie más.
        (
            format!("web1,!db1,web1 {OLD}\n"),
            format!("web1,!db1,web1 {NEW}\n"),
        ),
    ] {
        assert_eq!(after(&before, "web1", 22), expected);
    }
}

/// `web1,10.0.0.5 ssh-ed25519 …`: del otro nombre nadie ha comprobado nada, así
/// que se queda como estaba.
#[test]
fn the_other_names_of_a_shared_line_keep_their_key() {
    for (before, expected) in [
        (
            format!("db1 {OLD}\nweb1,10.0.0.5 {OLD} nota\ndb2 {OLD}\n"),
            format!("db1 {OLD}\n10.0.0.5 {OLD} nota\nweb1 {NEW}\ndb2 {OLD}\n"),
        ),
        // La última línea, sin salto, y uno de Windows.
        (
            format!("10.0.0.5,Web1 {OLD}"),
            format!("10.0.0.5 {OLD}\nWeb1 {NEW}\n"),
        ),
        (
            format!("a,web1,b {OLD}\r\nc {OLD}\r\n"),
            format!("a,b {OLD}\r\nweb1 {NEW}\r\nc {OLD}\r\n"),
        ),
        // Un comodín que lo incluye sigue valiendo para los demás.
        (
            format!("web* {OLD}\n"),
            format!("web*,!web1 {OLD}\nweb1 {NEW}\n"),
        ),
        (
            format!("web*,web1 {OLD}\n"),
            format!("web*,!web1 {OLD}\nweb1 {NEW}\n"),
        ),
    ] {
        assert_eq!(after(&before, "web1", 22), expected);
        let file = File::new(expected.as_bytes());
        assert_eq!(file.status("web1", 22, NEW), Status::Known);
        assert_eq!(
            file.status("web1", 22, OLD),
            Status::Changed(vec![key(NEW)]),
            "{expected}"
        );
    }
}

#[test]
fn several_lines_of_the_same_server_end_up_in_one() {
    // Suyas, compartidas y repetidas: la clave nueva se escribe una vez y la
    // de antes no se queda en ninguna.
    let before = format!("web1,db1 {OLD}\nweb1 {OLD} primera\nweb1 {OLD} segunda\n");
    let expected = format!("db1 {OLD}\nweb1 {NEW} primera\n");
    assert_eq!(after(&before, "web1", 22), expected);
    // Si otro programa ya la había escrito, solo se quita la de antes.
    let before = format!("web1 {OLD}\nweb1 {NEW}\n");
    assert_eq!(after(&before, "web1", 22), format!("web1 {NEW}\n"));
    // Y si no hay nada que cambiar, no se cambia nada.
    for same in [format!("web1 {NEW}\n"), format!("db1 {OLD}\n")] {
        assert_eq!(after(&same, "web1", 22), same);
    }
}

/// El `ssh` del sistema apunta las claves de todos los tipos que tiene un
/// servidor. Cuando cambia, no vale ya ninguna: si no, quien se hubiera hecho
/// con la RSA de antes seguiría entrando sin preguntas.
#[test]
fn the_old_keys_of_every_type_stop_being_valid() {
    for (before, expected) in [
        // La nueva va en la línea de su tipo, esté donde esté.
        (
            format!("web1 {OLD_RSA} a\nweb1 {OLD} b\ndb1 {OLD_RSA}\nweb1 {OLD_ECDSA} c\n"),
            format!("web1 {NEW} b\ndb1 {OLD_RSA}\n"),
        ),
        // Mejor en una que era solo suya que en una compartida.
        (
            format!("web1,db1 {OLD}\nweb1 {OLD_RSA} a\n"),
            format!("db1 {OLD}\nweb1 {NEW} a\n"),
        ),
        // Las dos compartidas: se le quita de las dos y se apunta una vez,
        // detrás de la de su tipo.
        (
            format!("web1,db1 {OLD_RSA}\nweb1,db1 {OLD}\n"),
            format!("db1 {OLD_RSA}\ndb1 {OLD}\nweb1 {NEW}\n"),
        ),
        // Con la nueva ya escrita, se quitan igual.
        (
            format!("web1 {NEW}\nweb1 {OLD_RSA}\nweb* {OLD_ECDSA}\n"),
            format!("web1 {NEW}\nweb*,!web1 {OLD_ECDSA}\n"),
        ),
    ] {
        assert_eq!(after(&before, "web1", 22), expected);
        let file = File::new(expected.as_bytes());
        assert_eq!(file.status("web1", 22, NEW), Status::Known);
        for old in [OLD, OLD_RSA, OLD_ECDSA] {
            assert_eq!(
                file.status("web1", 22, old),
                Status::Changed(vec![key(NEW)]),
                "{expected}"
            );
        }
    }
}

#[test]
fn a_key_of_another_type_takes_the_place_of_the_saved_ones() {
    let before = format!("web1 {OLD_RSA} vieja\ndb1 {OLD}\nweb1 {OLD_ECDSA}\n");
    let expected = format!("web1 {NEW} vieja\ndb1 {OLD}\n");
    assert_eq!(after(&before, "web1", 22), expected);
    // Una ECDSA de otra curva también es de otro tipo.
    assert!(!same_kind(
        &key(NEW_ECDSA).algorithm(),
        &Algorithm::Ecdsa {
            curve: russh::keys::EcdsaCurve::NistP384
        }
    ));
}

#[test]
fn a_copy_is_left_and_the_permissions_are_kept() {
    let content = format!("# uno\nweb1 {OLD}\n");
    let file = File::new(content.as_bytes());
    std::fs::write(backup_file(&file.path), "la copia de otro día").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file.path, std::fs::Permissions::from_mode(0o640)).unwrap();
    }
    replace(&file.path, "web1", 22, &key(NEW)).unwrap();
    assert_eq!(file.text(), format!("# uno\nweb1 {NEW}\n"));
    assert_eq!(
        std::fs::read_to_string(backup_file(&file.path)).unwrap(),
        content
    );
    // (Sin restos de los ficheros a medias.)
    assert_eq!(file.names(), ["known_hosts", "known_hosts.old"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [file.path.clone(), backup_file(&file.path)] {
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o640, "{}", path.display());
        }
    }
    // Sin nada que cambiar, ni se toca ni se pisa la copia.
    replace(&file.path, "web1", 22, &key(NEW)).unwrap();
    assert_eq!(
        std::fs::read_to_string(backup_file(&file.path)).unwrap(),
        content
    );
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_still_is_one() {
    let file = File::new(format!("web1 {OLD}\n").as_bytes());
    let real = file.dir.join("de-verdad");
    std::fs::rename(&file.path, &real).unwrap();
    std::os::unix::fs::symlink("de-verdad", &file.path).unwrap();
    replace(&file.path, "web1", 22, &key(NEW)).unwrap();
    assert!(file.path.is_symlink());
    assert_eq!(
        std::fs::read_to_string(&real).unwrap(),
        format!("web1 {NEW}\n")
    );
}

#[test]
fn a_read_only_file_is_not_touched() {
    let content = format!("web1 {OLD}\n");
    let file = File::new(content.as_bytes());
    let mut permissions = std::fs::metadata(&file.path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&file.path, permissions.clone()).unwrap();
    let error = replace(&file.path, "web1", 22, &key(NEW)).unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("known_hosts"), "{error}");
    assert!(error.contains(tr("es de solo lectura")), "{error}");
    assert_eq!(file.text(), content);
    assert_eq!(file.names(), ["known_hosts"]);
    // (En Windows no se puede borrar mientras lo sea.)
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&file.path, permissions).unwrap();
}

#[test]
fn a_new_server_goes_at_the_end() {
    let file = File::new(format!("db1 {OLD}").as_bytes());
    learn(&file.path, "web1", 2222, &key(NEW)).unwrap();
    let one_line = format!("db1 {OLD}\n[web1]:2222 {NEW}\n");
    assert_eq!(file.text(), one_line);
    assert_eq!(file.status("web1", 2222, NEW), Status::Known);
    // Otra conexión que preguntaba por la misma no la apunta otra vez.
    learn(&file.path, "web1", 2222, &key(NEW)).unwrap();
    assert_eq!(file.text(), one_line);
}

#[test]
fn the_saved_types_are_asked_for_first() {
    let rsa = |hash| Algorithm::Rsa { hash };
    let ecdsa = key(OLD_ECDSA).algorithm();
    let (sha512, sha256) = (Some(HashAlg::Sha512), Some(HashAlg::Sha256));
    let factory = vec![Algorithm::Ed25519, ecdsa.clone(), rsa(sha512), rsa(sha256)];
    let asked = |content: &str, host: &str| {
        let file = File::new(content.as_bytes());
        let mut offered = factory.clone();
        prefer_saved(&file.path, host, 22, &mut offered);
        offered
    };
    let saved = format!("web1 {OLD_RSA}\ndb1 {OLD_RSA}\ndb1 {OLD_ECDSA}\n");
    // Las RSA van juntas y en su orden; lo demás, como estaba.
    assert_eq!(
        asked(&saved, "web1"),
        [rsa(sha512), rsa(sha256), Algorithm::Ed25519, ecdsa.clone()]
    );
    assert_eq!(
        asked(&saved, "db1"),
        [ecdsa.clone(), rsa(sha512), rsa(sha256), Algorithm::Ed25519]
    );
    // De uno que no está, o que solo está revocado, no se cambia nada.
    for content in [saved, format!("@revoked web2 {OLD_RSA}\n")] {
        assert_eq!(asked(&content, "web2"), factory);
    }
}
