//! Pruebas de la lectura de KeePass. Las bases se generan aquí mismo con la
//! propia librería (que en las pruebas sí lleva su parte de escritura).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;

use ::keepass::config::KdfConfig;
use ::keepass::db::fields;

use super::*;
use crate::model::Protocol;
use crate::ssh::{PromptRequest, SecretAnswer};

const MASTER: &str = "maestra de KeePass ñ";
const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

/// Identificadores de las entradas de la base de ejemplo.
struct Sample {
    file: PathBuf,
    web: Uuid,
    db: Uuid,
    loose: Uuid,
    old: Uuid,
    nameless: Uuid,
}

impl Sample {
    fn reference(&self, entry: Uuid) -> KeePassRef {
        KeePassRef {
            file: self.file.display().to_string(),
            entry,
            path: "de la ficha".into(),
            ..Default::default()
        }
    }
}

/// Una entrada nueva con un identificador fijo: así, al reescribir la base,
/// sus entradas siguen siendo las mismas (como al editarla con KeePass).
fn entry<'a>(
    group: &'a mut ::keepass::db::GroupMut<'_>,
    number: u128,
) -> ::keepass::db::EntryMut<'a> {
    group
        .add_entry_with_id(Uuid::from_u128(0x6b70_0000 + number).into())
        .unwrap()
}

/// Escribe en `file` una base con grupos, subgrupos, TOTP y papelera.
/// `web_password` es la contraseña de la entrada «web-01».
fn write_sample(file: &Path, master: &str, key_file: Option<&[u8]>, web_password: &str) -> Sample {
    let mut db = ::keepass::Database::new();
    // Derivación rápida: aquí no se prueba su coste.
    db.config.kdf_config = KdfConfig::Aes { rounds: 64 };
    let mut root = db.root_mut();
    let loose = entry(&mut root, 1)
        .edit(|e| {
            e.set_unprotected(fields::TITLE, "suelta");
            e.set_unprotected(fields::USERNAME, "root");
            e.set_protected(fields::PASSWORD, "pw-suelta");
        })
        .id()
        .uuid();
    let mut servers = root.add_group();
    servers.name = "Servidores".into();
    servers.tags = vec!["Producción".into()];
    let web = entry(&mut servers, 2)
        .edit(|e| {
            e.tags = vec!["web".into(), "Cliente Acme".into(), " ".into()];
            e.set_unprotected(fields::TITLE, "web-01");
            e.set_unprotected(fields::USERNAME, "deploy");
            e.set_protected(fields::PASSWORD, web_password);
            e.set_protected(
                fields::OTP,
                format!("otpauth://totp/web:deploy?secret={SECRET}&period=30&digits=6&issuer=web"),
            );
        })
        .id()
        .uuid();
    let nameless = entry(&mut servers, 3)
        .edit(|e| {
            e.set_unprotected(fields::TITLE, "sin usuario");
            e.set_protected(fields::PASSWORD, "pw-sin-usuario");
        })
        .id()
        .uuid();
    let mut databases = servers.add_group();
    databases.name = "Bases".into();
    let db_entry = entry(&mut databases, 4)
        .edit(|e| {
            e.set_unprotected(fields::TITLE, "db-01");
            e.set_unprotected(fields::USERNAME, "postgres");
            e.set_protected(fields::PASSWORD, "pw-db");
            // Como lo guardan los complementos antiguos de KeePass.
            e.set_protected("TOTP Seed", SECRET);
            e.set_unprotected("TOTP Settings", "60;8");
        })
        .id()
        .uuid();
    let mut root = db.root_mut();
    let mut bin = root.add_group();
    bin.name = "Papelera".into();
    let bin_id = bin.id().uuid();
    let old = entry(&mut bin, 5)
        .edit(|e| {
            e.set_unprotected(fields::TITLE, "vieja");
            e.set_protected(fields::PASSWORD, "pw-vieja");
        })
        .id()
        .uuid();
    db.meta.recyclebin_uuid = Some(bin_id);

    let mut key = ::keepass::DatabaseKey::new();
    if !master.is_empty() {
        key = key.with_password(master);
    }
    if let Some(mut bytes) = key_file {
        key = key.with_keyfile(&mut bytes).unwrap();
    }
    let mut out = Vec::new();
    db.save(&mut out, key).unwrap();
    // La base se relee cuando cambian su tamaño o su fecha. En Windows el
    // reloj de los ficheros avanza a saltos de unos 15 ms y la base cifrada
    // puede quedar del mismo tamaño: al reescribirla en la misma prueba, la
    // fecha nueva se adelanta a mano para que no coincida con la anterior.
    let before = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    std::fs::write(file, out).unwrap();
    if let Some(before) = before {
        let written = std::fs::File::options().write(true).open(file).unwrap();
        if written.metadata().unwrap().modified().unwrap() <= before {
            written
                .set_modified(before + std::time::Duration::from_secs(1))
                .unwrap();
        }
    }
    Sample {
        file: file.to_path_buf(),
        web,
        db: db_entry,
        loose,
        old,
        nameless,
    }
}

fn sample(dir: &Path) -> Sample {
    write_sample(&dir.join("claves.kdbx"), MASTER, None, "s3cr3t-ñ")
}

#[test]
fn entries_come_with_user_password_totp_and_group() {
    let dir = tempfile::tempdir().unwrap();
    let sample = sample(dir.path());
    let db = open_file(&sample.file, None, MASTER).unwrap();
    assert!(!db.truncated);
    // La de la papelera no cuenta como entrada viva.
    assert_eq!(db.len(), 4);
    let paths: Vec<String> = db.entries().map(Entry::path).collect();
    assert_eq!(
        paths,
        [
            "suelta",
            "Servidores / sin usuario",
            "Servidores / web-01",
            "Servidores / Bases / db-01"
        ]
    );

    let web = db.find(sample.web).unwrap();
    assert_eq!(
        (web.username.as_str(), web.password()),
        ("deploy", "s3cr3t-ñ")
    );
    assert_eq!(web.group, "Servidores");
    let expected = Totp::parse(SECRET).unwrap();
    assert_eq!(web.totp().unwrap().code_at(59), expected.code_at(59));

    // Subgrupo, y TOTP en los atributos antiguos (60 s, 8 cifras).
    let db01 = db.find(sample.db).unwrap();
    assert_eq!(db01.group, "Servidores / Bases");
    assert_eq!(db01.password(), "pw-db");
    let totp = db01.totp().unwrap();
    assert_eq!((totp.period, totp.digits), (60, 8));

    let loose = db.find(sample.loose).unwrap();
    assert_eq!((loose.group.as_str(), loose.password()), ("", "pw-suelta"));
    assert!(loose.totp().is_none());
    assert!(db.find(sample.nameless).unwrap().username.is_empty());
    assert!(db.find(sample.old).unwrap().recycled);
    assert!(db.find(Uuid::new_v4()).is_none());

    // Se busca por título, grupo o usuario, sin distinguir mayúsculas.
    let found = |needle: &str| -> Vec<String> { db.search(needle).map(Entry::path).collect() };
    assert_eq!(found("WEB"), ["Servidores / web-01"]);
    assert_eq!(found("postgres"), ["Servidores / Bases / db-01"]);
    assert_eq!(found("bases"), ["Servidores / Bases / db-01"]);
    assert_eq!(found("vieja"), Vec::<String>::new());
    assert_eq!(found("").len(), 4);

    // Y por las etiquetas de KeePass, propias y de los grupos: enteras tras
    // un «#» (los espacios son guiones) y a medias como una palabra más.
    assert_eq!(web.tags, ["web", "Cliente-Acme", "Producción"]);
    assert_eq!(db01.tags, ["Producción"]);
    assert!(loose.tags.is_empty());
    assert_eq!(found("#produccion").len(), 3);
    assert_eq!(found("produ postgres"), ["Servidores / Bases / db-01"]);
    assert_eq!(found("#cliente-acme"), ["Servidores / web-01"]);
    assert_eq!(found("deploy #web"), ["Servidores / web-01"]);
    assert_eq!(found("#produ"), Vec::<String>::new());
    // Dos palabras que no van seguidas.
    assert_eq!(found("01 servidores").len(), 2);
}

#[test]
fn other_totp_formats_are_understood() {
    let totp_of = |attributes: &[(&str, &str)]| {
        let mut db = ::keepass::Database::new();
        let id = db
            .root_mut()
            .add_entry()
            .edit(|e| {
                for (name, value) in attributes {
                    e.set_protected(*name, *value);
                }
            })
            .id();
        let entry = db.entry(id).unwrap();
        otp_of(&entry).and_then(|text| Totp::parse(&text).ok())
    };
    let plain = Totp::parse(SECRET).unwrap();
    // Solo el secreto, en base32.
    assert_eq!(totp_of(&[("otp", SECRET)]), Some(plain.clone()));
    // Formato antiguo de KeePassXC.
    let old = totp_of(&[("otp", &format!("key={SECRET}&step=45&size=7"))]).unwrap();
    assert_eq!((old.period, old.digits), (45, 7));
    // KeePass 2.
    let native = totp_of(&[
        ("TimeOtp-Secret-Base32", SECRET),
        ("TimeOtp-Algorithm", "HMAC-SHA-256"),
        ("TimeOtp-Length", "8"),
    ])
    .unwrap();
    assert_eq!(native.algorithm, crate::totp::TotpAlgorithm::Sha256);
    assert_eq!((native.period, native.digits), (30, 8));
    // Los códigos de Steam no son cifras: no se ofrecen.
    assert_eq!(
        totp_of(&[(
            "otp",
            &format!("otpauth://totp/x?secret={SECRET}&encoder=steam")
        )]),
        None
    );
    assert_eq!(
        totp_of(&[("TOTP Seed", SECRET), ("TOTP Settings", "30;S")]),
        None
    );
    // Lo que no se entiende no rompe nada.
    assert_eq!(totp_of(&[("otp", "esto no es un secreto!")]), None);
    assert_eq!(totp_of(&[]), None);
}

#[test]
fn wrong_password_and_key_file() {
    let dir = tempfile::tempdir().unwrap();
    let sample = sample(dir.path());
    assert_eq!(
        open_file(&sample.file, None, "otra").err(),
        Some(OpenError::WrongKey)
    );
    assert_eq!(
        open_file(&sample.file, None, "").err(),
        Some(OpenError::WrongKey)
    );

    // Con contraseña y fichero de clave hacen falta los dos.
    let key_path = dir.path().join("base.keyx");
    let key_bytes = b"un fichero de clave cualquiera".to_vec();
    std::fs::write(&key_path, &key_bytes).unwrap();
    let both = write_sample(&dir.path().join("dos.kdbx"), MASTER, Some(&key_bytes), "x");
    assert!(open_file(&both.file, Some(&key_path), MASTER).is_ok());
    assert_eq!(
        open_file(&both.file, None, MASTER).err(),
        Some(OpenError::WrongKey)
    );
    assert_eq!(
        open_file(&both.file, Some(&key_path), "otra").err(),
        Some(OpenError::WrongKey)
    );
    let other_key = dir.path().join("otra.keyx");
    std::fs::write(&other_key, b"otro fichero").unwrap();
    assert_eq!(
        open_file(&both.file, Some(&other_key), MASTER).err(),
        Some(OpenError::WrongKey)
    );
    let missing = open_file(&both.file, Some(&dir.path().join("no-esta.keyx")), MASTER);
    assert!(matches!(missing.err(), Some(OpenError::KeyFile(_))));

    // Solo con fichero de clave, sin contraseña.
    let only_key = write_sample(&dir.path().join("solo.kdbx"), "", Some(&key_bytes), "y");
    let db = open_file(&only_key.file, Some(&key_path), "").unwrap();
    assert_eq!(db.find(only_key.web).unwrap().password(), "y");
}

#[test]
fn missing_truncated_and_foreign_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let sample = sample(dir.path());
    let missing = open_file(&dir.path().join("no-esta.kdbx"), None, MASTER);
    assert!(matches!(missing.err(), Some(OpenError::Missing(_))));

    let whole = std::fs::read(&sample.file).unwrap();
    let cut = dir.path().join("cortada.kdbx");
    // Cortada en la firma, en la cabecera, en el cuerpo y a falta de un byte.
    for keep in [0, 5, 12, 40, 200, whole.len() / 2, whole.len() - 1] {
        std::fs::write(&cut, &whole[..keep]).unwrap();
        let error = open_file(&cut, None, MASTER).err();
        assert!(
            matches!(error, Some(OpenError::Invalid(_))),
            "con {keep} bytes: {error:?}"
        );
    }
    // Un byte cambiado en el cuerpo: lo delata su código de autenticación.
    let mut tampered = whole.clone();
    let last = tampered.len() - 10;
    tampered[last] ^= 1;
    std::fs::write(&cut, &tampered).unwrap();
    assert!(matches!(
        open_file(&cut, None, MASTER).err(),
        Some(OpenError::Invalid(_))
    ));
    // Otros ficheros: texto, una base KDB antigua (otra firma), ceros.
    let old_kdb = [0x03, 0xD9, 0xA2, 0x9A, 0x65, 0xFB, 0x4B, 0xB5, 0, 0, 3, 0];
    for content in [&b"no soy una base"[..], &old_kdb, &[0u8; 4096]] {
        std::fs::write(&cut, content).unwrap();
        assert!(matches!(
            open_file(&cut, None, MASTER).err(),
            Some(OpenError::Invalid(_))
        ));
    }
    // El mensaje dice qué fichero es y qué le pasa.
    let text = OpenError::Invalid("su cabecera está incompleta".into()).to_string();
    assert_eq!(
        text,
        "la base de KeePass no es válida: su cabecera está incompleta"
    );
}

/// Cabecera KDBX 4 con los parámetros de derivación indicados.
fn kdbx4_header(parameters: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut dictionary = vec![0x00, 0x01];
    for (name, value) in parameters {
        dictionary.push(if value.len() == 4 { 0x04 } else { 0x05 });
        dictionary.extend((name.len() as u32).to_le_bytes());
        dictionary.extend(*name);
        dictionary.extend((value.len() as u32).to_le_bytes());
        dictionary.extend(*value);
    }
    dictionary.push(0);
    let mut header = vec![0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5, 0, 0, 4, 0];
    // Un campo cualquiera antes (el cifrado) y los parámetros después.
    header.extend([2, 16, 0, 0, 0]);
    header.extend([0u8; 16]);
    header.push(11);
    header.extend((dictionary.len() as u32).to_le_bytes());
    header.extend(dictionary);
    header.extend([0, 0, 0, 0, 0]);
    header
}

#[test]
fn absurd_key_derivation_costs_are_refused_before_deriving() {
    let mib = |n: u64| (n * 1024 * 1024).to_le_bytes();
    let passes = |n: u64| n.to_le_bytes();
    // Lo que usa KeePassXC de fábrica (y bastante más) pasa.
    for (memory, iterations) in [(64, 10), (256, 20), (1024, 8)] {
        let header = kdbx4_header(&[
            (b"M", &mib(memory)),
            (b"I", &passes(iterations)),
            (b"P", &2u32.to_le_bytes()),
        ]);
        assert_eq!(
            check_header(&header).map(|_| ()),
            Ok(()),
            "{memory} MiB × {iterations}"
        );
    }
    let refused = |header: Vec<u8>| match check_header(&header) {
        Err(OpenError::Invalid(detail)) => detail,
        other => panic!("se esperaba un rechazo: {other:?}"),
    };
    // Memoria, trabajo total, hilos y rondas desmedidos.
    let huge = refused(kdbx4_header(&[(b"M", &mib(1 << 20)), (b"I", &passes(2))]));
    assert!(
        huge.contains("coste desmedido") && huge.contains("MiB"),
        "{huge}"
    );
    let slow = refused(kdbx4_header(&[(b"M", &mib(512)), (b"I", &passes(1000))]));
    assert!(slow.contains("1000 pasadas sobre 512 MiB"), "{slow}");
    let lanes = refused(kdbx4_header(&[(b"P", &100_000u32.to_le_bytes())]));
    assert!(lanes.contains("100000 hilos"), "{lanes}");
    let rounds = refused(kdbx4_header(&[(b"R", &u64::MAX.to_le_bytes())]));
    assert!(rounds.contains("rondas de AES"), "{rounds}");
    // Un valor repetido no se cuela: se miran todos.
    let twice = refused(kdbx4_header(&[
        (b"M", &mib(64)),
        (b"I", &passes(10)),
        (b"M", &mib(1 << 30)),
    ]));
    assert!(twice.contains("coste desmedido"), "{twice}");
    // Un valor de tamaño raro tampoco se da por bueno.
    assert!(refused(kdbx4_header(&[(b"M", &[1, 2, 3])])).contains("mal formado"));

    // KDBX 3: las rondas van en su propio campo, de 8 bytes.
    let kdbx3 = |rounds: u64| {
        let mut header = vec![0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5, 1, 0, 3, 0];
        header.extend([6, 8, 0]);
        header.extend(rounds.to_le_bytes());
        header.extend([0, 4, 0, 13, 10, 13, 10]);
        header
    };
    assert_eq!(check_header(&kdbx3(60_000)).map(|h| h.major), Ok(3));
    assert!(refused(kdbx3(u64::MAX / 2)).contains("rondas de AES"));
    // Sin parámetros de derivación no es una cabecera completa.
    let mut bare = vec![0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5, 0, 0, 4, 0];
    bare.extend([0, 0, 0, 0, 0]);
    assert!(refused(bare).contains("incompleta"));
    // Una versión que no se conoce.
    let future = [0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5, 0, 0, 9, 0];
    assert!(refused(future.to_vec()).contains("KDBX 3 o 4"));

    // Y de verdad no se llega a derivar: con una base real a la que se le
    // sube el coste, el rechazo es inmediato.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cara.kdbx");
    let mut db = ::keepass::Database::new();
    db.config.kdf_config = KdfConfig::Aes { rounds: 64 };
    let mut out = Vec::new();
    db.save(
        &mut out,
        ::keepass::DatabaseKey::new().with_password(MASTER),
    )
    .unwrap();
    // Las rondas van como «R» (1 byte de nombre) y 8 bytes de valor.
    let marker = [0x05, 1, 0, 0, 0, b'R', 8, 0, 0, 0];
    let at = out
        .windows(marker.len())
        .position(|window| window == marker)
        .expect("parámetro R en la cabecera")
        + marker.len();
    out[at..at + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    std::fs::write(&file, &out).unwrap();
    let started = std::time::Instant::now();
    let error = open_file(&file, None, MASTER).err();
    assert!(matches!(error, Some(OpenError::Invalid(_))), "{error:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn references_are_cleaned_and_validated() {
    let mut reference = KeePassRef {
        file: "  ~/claves.kdbx\n".into(),
        key_file: "\tbase.keyx ".into(),
        path: "Grupo /\u{0} Título".into(),
        ..Default::default()
    };
    reference.clean();
    assert_eq!(reference.file, "~/claves.kdbx");
    assert_eq!(reference.key_file, "base.keyx");
    assert_eq!(reference.path, "Grupo / Título");
    assert_eq!(reference.file_name(), "claves.kdbx");
    assert!(!reference.is_complete());
    assert!(reference.validate().unwrap_err().contains("entrada"));
    reference.entry = Uuid::new_v4();
    assert!(reference.is_complete() && reference.validate().is_ok());
    assert_eq!(reference.entry_label(), "Grupo / Título");
    reference.file.clear();
    assert!(reference.validate().unwrap_err().contains("fichero"));

    // Se guarda con nombres en español y sin lo que está vacío.
    reference.file = "~/claves.kdbx".into();
    reference.key_file.clear();
    let json = serde_json::to_value(&reference).unwrap();
    assert_eq!(json["fichero"], "~/claves.kdbx");
    assert_eq!(json["ruta"], "Grupo / Título");
    assert!(json.get("fichero_clave").is_none() && json.get("sin_totp").is_none());
    let back: KeePassRef = serde_json::from_value(json).unwrap();
    assert_eq!(back, reference);

    // El nombre en el baúl va por la ruta escrita; una desmedida se resume.
    assert_eq!(vault_key(" ~/claves.kdbx "), "keepass/~/claves.kdbx");
    let long = vault_key(&"x".repeat(500));
    assert!(
        long.starts_with("keepass/sha256:") && long.len() < 60,
        "{long}"
    );
}

// --- Bases abiertas durante la sesión -----------------------------------

/// Quien está al teclado: contesta, por orden, lo que se le dice (`None`
/// es cancelar) y apunta lo que le preguntan.
struct Human {
    answers: Mutex<Vec<Option<(&'static str, bool)>>>,
    asked: Mutex<Vec<String>>,
    prompts: AtomicUsize,
}

impl Human {
    fn new(answers: &[Option<(&'static str, bool)>]) -> Arc<Self> {
        Arc::new(Self {
            answers: Mutex::new(answers.to_vec()),
            asked: Mutex::new(vec![]),
            prompts: AtomicUsize::new(0),
        })
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    fn prompter(self: &Arc<Self>) -> Prompter {
        let human = self.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(request) = rx.recv() {
                let PromptRequest::Secret { reply, message, .. } = request else {
                    continue;
                };
                human.prompts.fetch_add(1, Ordering::SeqCst);
                human.asked.lock().unwrap().push(message);
                let mut answers = human.answers.lock().unwrap();
                let answer = if answers.is_empty() {
                    None
                } else {
                    answers.remove(0)
                };
                let _ = reply.send(answer.map(|(value, save)| SecretAnswer {
                    value: value.to_string(),
                    save,
                }));
            }
        });
        Prompter::new(tx, Arc::new(|| {}))
    }
}

fn quiet(_: String) {}

#[tokio::test(flavor = "multi_thread")]
async fn the_master_password_is_asked_once_and_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let sample = sample(dir.path());
    let store = Arc::new(Store::default());
    let reference = sample.reference(sample.web);

    // La primera vez se pregunta (y a la segunda acierta).
    let human = Human::new(&[Some(("mala", false)), Some((MASTER, false))]);
    let found = store
        .lookup(&reference, &human.prompter(), &quiet)
        .await
        .unwrap();
    assert_eq!(found.username, "deploy");
    assert_eq!(found.password.as_str(), "s3cr3t-ñ");
    assert!(found.totp.is_some());
    let asked = human.asked();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(
        asked[0],
        "Contraseña maestra de la base de KeePass «claves.kdbx»"
    );
    assert!(asked[1].starts_with("Esa no es."), "{}", asked[1]);
    assert!(store.is_open(&reference));
    // No se pidió guardarla.
    assert!(store.take_pending_saves().is_empty());

    // Después, ni esa entrada ni otra de la misma base preguntan nada.
    let nobody = Human::new(&[]);
    let again = store
        .lookup(&sample.reference(sample.db), &nobody.prompter(), &quiet)
        .await
        .unwrap();
    assert_eq!(again.password.as_str(), "pw-db");
    assert!(nobody.asked().is_empty());

    // Si la base cambia en disco se relee sola, con la contraseña recordada.
    write_sample(&sample.file, MASTER, None, "contraseña-nueva");
    let reread = store
        .lookup(&reference, &nobody.prompter(), &quiet)
        .await
        .unwrap();
    assert_eq!(reread.password.as_str(), "contraseña-nueva");
    assert!(nobody.asked().is_empty());

    // Si le cambian la contraseña maestra, se dice y se vuelve a preguntar.
    write_sample(&sample.file, "otra maestra", None, "tercera");
    let human = Human::new(&[Some(("otra maestra", true))]);
    let found = store
        .lookup(&reference, &human.prompter(), &quiet)
        .await
        .unwrap();
    assert_eq!(found.password.as_str(), "tercera");
    let asked = human.asked();
    assert!(asked[0].contains("ya no vale"), "{asked:?}");
    // Esta vez sí se pidió guardarla en el baúl de GodRemote.
    let saves = store.take_pending_saves();
    assert_eq!(saves.len(), 1);
    assert_eq!(saves[0].0, vault_key(&reference.file));
    assert_eq!(saves[0].1.as_str(), "otra maestra");

    // Al olvidar (el baúl se bloquea) hay que volver a darla.
    store.forget_all();
    assert_eq!(store.open_count(), 0);
    let nobody = Human::new(&[None]);
    let error = store
        .lookup(&reference, &nobody.prompter(), &quiet)
        .await
        .err()
        .unwrap();
    assert_eq!(error, "no se ha dado la contraseña maestra de KeePass");
    assert_eq!(nobody.asked().len(), 1);

    // Con la que ofrece el baúl de GodRemote no se pregunta.
    store.offer_master(&vault_key(&reference.file), "otra maestra");
    let nobody = Human::new(&[]);
    assert!(
        store
            .lookup(&reference, &nobody.prompter(), &quiet)
            .await
            .is_ok()
    );
    assert!(nobody.asked().is_empty());
    // Y si la del baúl ha dejado de valer, se dice.
    store.forget_all();
    store.offer_master(&vault_key(&reference.file), "caducada");
    let human = Human::new(&[Some(("otra maestra", false))]);
    assert!(
        store
            .lookup(&reference, &human.prompter(), &quiet)
            .await
            .is_ok()
    );
    assert!(
        human.asked()[0].contains("ya no vale"),
        "{:?}",
        human.asked()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn problems_are_explained() {
    let dir = tempfile::tempdir().unwrap();
    let sample = sample(dir.path());
    let store = Arc::new(Store::default());
    let nobody = Human::new(&[]);
    let lookup = async |reference: &KeePassRef, human: &Arc<Human>| {
        store
            .lookup(reference, &human.prompter(), &quiet)
            .await
            .map(|found| found.password.to_string())
    };

    // El fichero no está: no se pregunta nada.
    let mut gone = sample.reference(sample.web);
    gone.file = dir.path().join("no-esta.kdbx").display().to_string();
    let error = lookup(&gone, &nobody).await.unwrap_err();
    assert!(
        error.starts_with("no se puede leer la base de KeePass (")
            && error.contains("no-esta.kdbx"),
        "{error}"
    );
    // Referencia a medias.
    let mut partial = sample.reference(Uuid::nil());
    assert!(
        lookup(&partial, &nobody)
            .await
            .unwrap_err()
            .contains("Elige la entrada")
    );
    partial.file.clear();
    assert!(lookup(&partial, &nobody).await.is_err());
    assert!(nobody.asked().is_empty());

    // Tres contraseñas malas y se deja de preguntar.
    let wrong = Some(("mala", false));
    let human = Human::new(&[wrong, wrong, wrong, Some((MASTER, false))]);
    let error = lookup(&sample.reference(sample.web), &human)
        .await
        .unwrap_err();
    assert!(error.contains("no es correcta"), "{error}");
    assert_eq!(human.asked().len(), 3);

    // La entrada ya no existe, o está en la papelera.
    let human = Human::new(&[Some((MASTER, false))]);
    let error = lookup(&sample.reference(Uuid::new_v4()), &human)
        .await
        .unwrap_err();
    assert_eq!(
        error,
        "la entrada «de la ficha» ya no está en la base de KeePass «claves.kdbx»"
    );
    let error = lookup(&sample.reference(sample.old), &nobody)
        .await
        .unwrap_err();
    assert!(error.contains("está en la papelera"), "{error}");

    // Base truncada (la cabecera está entera: no se nota hasta abrirla).
    let whole = std::fs::read(&sample.file).unwrap();
    let cut = dir.path().join("cortada.kdbx");
    std::fs::write(&cut, &whole[..whole.len() / 2]).unwrap();
    let mut broken = sample.reference(sample.web);
    broken.file = cut.display().to_string();
    let human = Human::new(&[Some((MASTER, false))]);
    let error = lookup(&broken, &human).await.unwrap_err();
    assert!(error.contains("la base de KeePass no es válida"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn many_connections_at_once_ask_only_once() {
    let dir = tempfile::tempdir().unwrap();
    let sample = sample(dir.path());
    let reference = sample.reference(sample.web);

    // Diez a la vez, una sola pregunta.
    let store = Arc::new(Store::default());
    let human = Human::new(&[Some((MASTER, false))]);
    let prompter = human.prompter();
    let all = (0..10).map(|_| {
        let (store, reference, prompter) = (store.clone(), reference.clone(), prompter.clone());
        tokio::spawn(async move { store.lookup(&reference, &prompter, &quiet).await.is_ok() })
    });
    let mut ok = 0;
    for task in all.collect::<Vec<_>>() {
        ok += usize::from(task.await.unwrap());
    }
    assert_eq!(ok, 10);
    assert_eq!(human.prompts.load(Ordering::SeqCst), 1);

    // Y si se cancela, las que esperaban turno no vuelven a preguntar…
    let store = Arc::new(Store::default());
    let human = Human::new(&[]);
    let prompter = human.prompter();
    let all = (0..10).map(|_| {
        let (store, reference, prompter) = (store.clone(), reference.clone(), prompter.clone());
        tokio::spawn(async move { store.lookup(&reference, &prompter, &quiet).await.is_ok() })
    });
    let mut asked = 0;
    for task in all.collect::<Vec<_>>() {
        assert!(!task.await.unwrap());
        asked = human.prompts.load(Ordering::SeqCst);
    }
    // (Las que llegaron después de la cancelación sí pueden preguntar.)
    assert!((1..10).contains(&asked), "{asked} preguntas");
    // …pero la siguiente conexión sí.
    let human = Human::new(&[Some((MASTER, false))]);
    assert!(
        store
            .lookup(&reference, &human.prompter(), &quiet)
            .await
            .is_ok()
    );
    assert_eq!(human.asked().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_file_alone_needs_no_question() {
    let dir = tempfile::tempdir().unwrap();
    let key_path = dir.path().join("base.keyx");
    std::fs::write(&key_path, b"clave en fichero").unwrap();
    let sample = write_sample(
        &dir.path().join("solo.kdbx"),
        "",
        Some(b"clave en fichero"),
        "con-fichero",
    );
    let mut reference = sample.reference(sample.web);
    reference.key_file = key_path.display().to_string();
    let store = Arc::new(Store::default());
    let nobody = Human::new(&[]);
    let found = store
        .lookup(&reference, &nobody.prompter(), &quiet)
        .await
        .unwrap();
    assert_eq!(found.password.as_str(), "con-fichero");
    assert!(nobody.asked().is_empty());
    // Nada que guardar en el baúl: no hay contraseña.
    assert!(store.take_pending_saves().is_empty());

    // Sin el fichero de clave, se explica.
    reference.key_file = dir.path().join("perdido.keyx").display().to_string();
    let error = store
        .lookup(&reference, &nobody.prompter(), &quiet)
        .await
        .err()
        .unwrap();
    assert!(error.contains("fichero de clave"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn hosts_get_password_user_and_totp_from_their_entry() {
    let dir = tempfile::tempdir().unwrap();
    let sample = sample(dir.path());
    let store = Arc::new(Store::default());
    store.offer_master(&vault_key(&sample.file.display().to_string()), MASTER);
    let nobody = Human::new(&[]);
    let prompter = nobody.prompter();

    // SSH con contraseña: usuario de la entrada (el equipo no tiene),
    // contraseña y TOTP.
    let ssh = Session {
        host: "web-01".into(),
        keepass: Some(sample.reference(sample.web)),
        ..Default::default()
    };
    let mut creds = Credentials::default();
    let filled = store
        .fill(&ssh, &mut creds, &prompter, &quiet)
        .await
        .unwrap();
    assert_eq!(filled.session.username, "deploy");
    assert_eq!(creds.password.as_deref(), Some("s3cr3t-ñ"));
    assert!(creds.passphrase.is_none());
    assert!(creds.totp.is_some());

    // El usuario del equipo manda; su propio TOTP, también; y se puede
    // pedir que no se use el de la entrada.
    let own_totp = Totp::parse("JBSWY3DPEHPK3PXP").unwrap();
    let mut named = ssh.clone();
    named.username = "ana".into();
    let mut creds = Credentials {
        totp: Some(own_totp.clone()),
        password: Some("la del baúl".into()),
        ..Default::default()
    };
    let filled = store
        .fill(&named, &mut creds, &prompter, &quiet)
        .await
        .unwrap();
    assert_eq!(filled.session.username, "ana");
    assert_eq!(creds.password.as_deref(), Some("s3cr3t-ñ"));
    assert_eq!(creds.totp, Some(own_totp));
    named.keepass.as_mut().unwrap().no_totp = true;
    let mut creds = Credentials::default();
    store
        .fill(&named, &mut creds, &prompter, &quiet)
        .await
        .unwrap();
    assert!(creds.totp.is_none());

    // Con clave privada, la contraseña de la entrada es la passphrase.
    let mut keyed = named.clone();
    keyed.auth = AuthMethod::Key;
    let mut creds = Credentials::default();
    store
        .fill(&keyed, &mut creds, &prompter, &quiet)
        .await
        .unwrap();
    assert_eq!(creds.passphrase.as_deref(), Some("s3cr3t-ñ"));
    assert!(creds.password.is_none());

    // RDP y VNC: la contraseña (y el usuario, en RDP).
    let rdp = Session {
        protocol: Protocol::Rdp,
        host: "escritorio".into(),
        keepass: Some(sample.reference(sample.db)),
        ..Default::default()
    };
    let mut creds = Credentials::default();
    let filled = store
        .fill(&rdp, &mut creds, &prompter, &quiet)
        .await
        .unwrap();
    assert_eq!(filled.session.username, "postgres");
    assert_eq!(creds.password.as_deref(), Some("pw-db"));

    // Un equipo sin KeePass no se toca.
    let plain = Session::default();
    let mut creds = Credentials::default();
    assert!(
        store
            .fill(&plain, &mut creds, &prompter, &quiet)
            .await
            .is_none()
    );
    assert!(nobody.asked().is_empty());

    // Si KeePass no sirve, se dice en el aviso y en la siguiente pregunta,
    // y lo que hubiera (la contraseña del baúl) se conserva.
    let mut lost = named.clone();
    lost.keepass.as_mut().unwrap().entry = Uuid::new_v4();
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = notes.clone();
    let status = move |text: String| sink.lock().unwrap().push(text);
    let mut creds = Credentials {
        password: Some("la del baúl".into()),
        ..Default::default()
    };
    let human = Human::new(&[Some(("a mano", false))]);
    let filled = store
        .fill(&lost, &mut creds, &human.prompter(), &status)
        .await
        .unwrap();
    assert_eq!(creds.password.as_deref(), Some("la del baúl"));
    let notes = notes.lock().unwrap().join("\n");
    assert!(
        notes.contains("No se ha podido usar KeePass: la entrada «de la ficha» ya no está"),
        "{notes}"
    );
    let answer = filled
        .prompter
        .secret("SSH", "Contraseña para ana@web-01", false, true)
        .await
        .unwrap();
    assert_eq!(answer.value, "a mano");
    let asked = human.asked();
    assert!(
        asked[0].starts_with("No se ha podido usar KeePass: "),
        "{asked:?}"
    );
    assert!(
        asked[0].ends_with("\n\nContraseña para ana@web-01"),
        "{asked:?}"
    );
    // El aviso va solo en la primera pregunta.
    let _ = filled
        .prompter
        .secret("SSH", "Otra pregunta", false, true)
        .await;
    assert_eq!(human.asked()[1], "Otra pregunta");

    // Un equipo SSH sin usuario cuya entrada tampoco lo trae: se pregunta.
    let anonymous = Session {
        host: "sin-usuario".into(),
        keepass: Some(sample.reference(sample.nameless)),
        ..Default::default()
    };
    let human = Human::new(&[Some((" invitado ", false))]);
    let mut creds = Credentials::default();
    let filled = store
        .fill(&anonymous, &mut creds, &human.prompter(), &quiet)
        .await
        .unwrap();
    assert_eq!(filled.session.username, "invitado");
    assert_eq!(creds.password.as_deref(), Some("pw-sin-usuario"));
    assert!(human.asked()[0].starts_with("Usuario para sin-usuario"));

    // Lo mismo con un equipo FTP: sin usuario entraría como «anonymous» sin
    // decirlo. Con «Anónimo» marcado no hace falta.
    let ftp = Session {
        protocol: Protocol::Ftp,
        ..anonymous.clone()
    };
    let human = Human::new(&[Some(("ana", false))]);
    let mut creds = Credentials::default();
    let filled = store
        .fill(&ftp, &mut creds, &human.prompter(), &quiet)
        .await
        .unwrap();
    assert_eq!(filled.session.username, "ana");
    assert!(human.asked()[0].starts_with("Usuario para sin-usuario"));
    let mut public = ftp.clone();
    public.ftp.anonymous = true;
    assert!(!needs_user(&public));
    assert!(needs_user(&ftp));
    assert!(!needs_user(&Session {
        protocol: Protocol::Rdp,
        ..ftp.clone()
    }));
}

#[test]
fn oversized_databases_are_cut_short() {
    // Más grupos anidados de los que se recorren: se lee hasta el tope y se
    // avisa, sin desbordar nada.
    let mut db = ::keepass::Database::new();
    let mut group = db.root_mut().add_group().id();
    for level in 0..MAX_DEPTH + 5 {
        let mut parent = find_group(&mut db, group);
        parent.name = format!("n{level}");
        parent.add_entry().set_unprotected(fields::TITLE, "e");
        group = parent.add_group().id();
    }
    let read = collect(&db);
    assert!(read.truncated);
    assert_eq!(read.len(), MAX_DEPTH);
    // Textos desmedidos: los nombres se recortan y un «secreto» enorme no
    // se da por contraseña.
    let mut db = ::keepass::Database::new();
    let id = db
        .root_mut()
        .add_entry()
        .edit(|e| {
            e.set_unprotected(fields::TITLE, "t".repeat(MAX_TEXT * 3));
            e.set_unprotected(fields::USERNAME, "u\n\u{7}x");
            e.set_protected(fields::PASSWORD, "p".repeat(MAX_SECRET + 1));
            e.tags = (0..1000)
                .map(|n| format!("{n}\n{}", "x".repeat(500)))
                .collect();
        })
        .id()
        .uuid();
    let read = collect(&db);
    let entry = read.find(id).unwrap();
    assert_eq!(entry.title.chars().count(), MAX_TEXT);
    assert_eq!(entry.username, "ux");
    assert!(!entry.has_password());
    assert_eq!(entry.tags.len(), tags::MAX_TAGS);
    let fits = |tag: &String| tag.chars().count() <= tags::MAX_TAG_LEN;
    assert!(entry.tags.iter().all(fits));
}

/// Un grupo cualquiera de la base, para seguir añadiéndole cosas.
fn find_group(
    db: &mut ::keepass::Database,
    id: ::keepass::db::GroupId,
) -> ::keepass::db::GroupMut<'_> {
    db.group_mut(id).expect("grupo")
}

/// Ejecuta `keepassxc-cli` con `input` por la entrada estándar.
fn keepassxc(home: &Path, args: &[&str], input: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let Ok(mut child) = Command::new("keepassxc-cli")
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child
        .wait_with_output()
        .is_ok_and(|out| out.status.success())
}

#[test]
fn files_written_by_keepassxc_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let pw = format!("{MASTER}\n");
    // Una creada por KeePassXC y otra importada de XML (las dos son KDBX
    // 3.1 en KeePassXC 2.7; las KDBX 4 las prueban las demás pruebas).
    if !keepassxc(
        home,
        &["db-create", "-t", "100", "-p", "creada.kdbx"],
        &pw.repeat(2),
    ) {
        eprintln!("OMITIDO: falta keepassxc-cli");
        return;
    }
    assert!(keepassxc(
        home,
        &["mkdir", "creada.kdbx", "Servidores"],
        &pw
    ));
    assert!(keepassxc(
        home,
        &[
            "add",
            "-u",
            "deploy",
            "-p",
            "creada.kdbx",
            "Servidores/web-01"
        ],
        &format!("{pw}pw de keepassxc\n")
    ));
    let output = std::process::Command::new("keepassxc-cli")
        .args(["export", "-f", "xml", "creada.kdbx"])
        .env("HOME", home)
        .current_dir(home)
        .stdin({
            std::fs::write(home.join("pw"), &pw).unwrap();
            std::fs::File::open(home.join("pw")).unwrap()
        })
        .output()
        .unwrap();
    // (`keepassxc-cli` no pone etiquetas: a la importada le llegan en el XML.)
    let xml = String::from_utf8(output.stdout).unwrap();
    let tagged = xml.replace("<Tags/>", "<Tags>producción;Cliente Acme</Tags>");
    assert_ne!(tagged, xml);
    std::fs::write(home.join("base.xml"), tagged).unwrap();
    assert!(keepassxc(
        home,
        &["import", "-p", "base.xml", "importada.kdbx"],
        &pw.repeat(2)
    ));

    for name in ["creada.kdbx", "importada.kdbx"] {
        let file = home.join(name);
        let data = std::fs::read(&file).unwrap();
        assert!(
            [3, 4].contains(&check_header(&data).unwrap().major),
            "{name}"
        );
        let db = open_file(&file, None, MASTER).unwrap();
        let web = db.search("web-01").next().expect("web-01");
        assert_eq!(web.path(), "Servidores / web-01");
        assert_eq!(
            (web.username.as_str(), web.password()),
            ("deploy", "pw de keepassxc")
        );
        let tagged = db.search("#Produccion #cliente-acme").count();
        assert_eq!(tagged, usize::from(name == "importada.kdbx"), "{name}");
        // Una contraseña mala es una contraseña mala, también en KDBX 3
        // (donde la librería lo da como un fallo de descifrado).
        assert_eq!(
            open_file(&file, None, "mala").err(),
            Some(OpenError::WrongKey),
            "{name}"
        );
        // Cortada (sin bloques enteros), no es «contraseña mala».
        let cut = home.join(format!("cortada-{name}"));
        std::fs::write(&cut, &data[..data.len() - 5]).unwrap();
        assert!(
            matches!(
                open_file(&cut, None, MASTER).err(),
                Some(OpenError::Invalid(_))
            ),
            "{name}"
        );
    }
}
