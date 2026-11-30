//! Pruebas de la lectura de Bitwarden: el JSON de `bw` (también el
//! malformado o desmedido), los errores, y el flujo entero contra un `bw` de
//! mentira (`tests/bitwarden/bw-falso.sh`).

#[cfg(unix)]
use std::sync::atomic::AtomicUsize;

use super::*;
#[cfg(unix)]
use crate::model::Protocol;
#[cfg(unix)]
use crate::ssh::{PromptRequest, SecretAnswer};

/// Secreto TOTP de ejemplo (el «Hello!» de los ejemplos de RFC 4226).
const SECRET: &str = "JBSWY3DPEHPK3PXP";
const MASTER: &str = "maestra de Bitwarden ñ";
/// La llave que da el `bw` de mentira.
const KEY: &str = "bGxhdmUtZGUtcHJ1ZWJhLTAxMjM0NTY3ODlhYmNkZWY=";

fn web_id() -> Uuid {
    Uuid::parse_str("4f69c39a-0502-4769-818d-b09b90077473").unwrap()
}

/// Una entrada como la imprime `bw get item` (copiada de un Vaultwarden).
fn item_json(id: Uuid, totp: &str) -> String {
    format!(
        r#"{{"type":1,"favorite":false,"reprompt":0,"id":"{id}","collectionIds":[],
        "object":"item","name":"web-01","fields":[{{"name":"pin","value":"1234","type":1}}],
        "login":{{"uris":[{{"match":null,"uri":"ssh://web-01.example"}}],"fido2Credentials":[],
        "username":"ana","password":"s3cr3t-ñ","totp":"{totp}","passwordRevisionDate":null}},
        "passwordHistory":[{{"lastUsedDate":"2026-01-01T00:00:00Z","password":"vieja"}}],
        "creationDate":"2026-11-29T21:13:21.493Z","revisionDate":"2026-11-29T21:13:21.493Z",
        "attachments":[]}}"#
    )
}

#[test]
fn the_reference_is_stored_in_spanish_and_checked() {
    let mut reference = BitwardenRef {
        item: web_id(),
        name: " web\n-01\u{1b}[2J ".into(),
        no_totp: true,
    };
    reference.clean();
    assert_eq!(reference.name, "web-01[2J");
    let text = serde_json::to_string(&reference).unwrap();
    assert_eq!(
        text,
        r#"{"entrada":"4f69c39a-0502-4769-818d-b09b90077473","nombre":"web-01[2J","sin_totp":true}"#
    );
    assert_eq!(
        serde_json::from_str::<BitwardenRef>(&text).unwrap(),
        reference
    );
    // Lo que falta se rellena con lo de fábrica (ficheros de antes).
    let bare: BitwardenRef = serde_json::from_str("{}").unwrap();
    assert!(!bare.is_complete());
    assert!(bare.validate().unwrap_err().contains("Elige la entrada"));
    assert_eq!(
        BitwardenRef {
            item: web_id(),
            ..Default::default()
        }
        .label(),
        web_id().to_string()
    );
    assert_eq!(reference.label(), "web-01[2J");
    // En la ficha de un equipo viaja con su nombre en español.
    let session = Session {
        bitwarden: Some(reference.clone()),
        ..Default::default()
    };
    let json = serde_json::to_string(&session).unwrap();
    assert!(json.contains(r#""bitwarden":{"entrada":"#), "{json}");
    let old: Session = serde_json::from_str(r#"{"id":"00000000-0000-0000-0000-000000000001"}"#)
        .unwrap_or_default();
    assert!(old.bitwarden.is_none());
}

#[test]
fn status_is_read_from_its_json() {
    let status = parse_status(
        br#"{"serverUrl":"https://127.0.0.1:8321","lastSync":"2026-11-29T21:13:11.374Z","userEmail":"ana@example.com","userId":"8dff022c","status":"locked"}"#,
    )
    .unwrap();
    assert_eq!(
        status,
        Status {
            state: VaultState::Locked,
            server: "https://127.0.0.1:8321".into(),
            email: "ana@example.com".into(),
        }
    );
    let fresh =
        parse_status(b"{\"serverUrl\":null,\"lastSync\":null,\"status\":\"unauthenticated\"}\n")
            .unwrap();
    assert_eq!(fresh.state, VaultState::Unauthenticated);
    assert!(fresh.server.is_empty() && fresh.email.is_empty());
    // Con un aviso delante, también.
    let noisy = parse_status(b"? A new version is available\n{\"status\":\"unlocked\"}").unwrap();
    assert_eq!(noisy.state, VaultState::Unlocked);
    // Lo que no es lo esperado no se da por bueno.
    for bad in [
        &b""[..],
        b"Your vault is locked.",
        b"{\"status\":\"maybe\"}",
        b"{\"status\":3}",
        b"{\"status\":\"locked\"",
        b"[\"locked\"]",
    ] {
        assert_eq!(parse_status(bad), Err(BwError::Malformed), "{bad:?}");
    }
    // Textos que vienen de fuera: sin caracteres de control y acotados.
    let long = format!(
        r#"{{"status":"locked","userEmail":"a\u001b[2J@b\nc","serverUrl":"{}"}}"#,
        "x".repeat(10_000)
    );
    let status = parse_status(long.as_bytes()).unwrap();
    assert_eq!(status.email, "a[2J@bc");
    assert_eq!(status.server.chars().count(), MAX_TEXT);
}

#[test]
fn listings_only_show_logins_and_never_keep_passwords() {
    let other = Uuid::new_v4();
    let org = Uuid::new_v4();
    let json = format!(
        r#"[
        {{"type":1,"id":"{web}","name":"web-01","login":{{"username":"ana","password":"s3cr3t",
          "totp":"{SECRET}","uris":[{{"uri":"ssh://web-01.example"}},{{"uri":"https://web-01"}},
          {{"match":3}}]}}}},
        {{"type":1,"id":"{other}","name":"Base\u0007 de datos","login":{{"uris":[]}}}},
        {{"type":1,"id":"{org}","name":"compartida","organizationId":"x","login":{{"username":7,
          "password":"","totp":null,"uris":"no es una lista"}}}},
        {{"type":2,"id":"{n}","name":"una nota segura","secureNote":{{"type":0}}}},
        {{"type":1,"id":"{d}","name":"borrada","deletedDate":"2026-11-29T21:13:34.089Z","login":{{}}}},
        {{"type":1,"id":"no-es-un-uuid","name":"rara","login":{{}}}},
        {{"type":"1","id":"{t}","name":"tipo en texto"}},
        {{"id":"{t}","name":"sin tipo"}}
        ]"#,
        web = web_id(),
        n = Uuid::new_v4(),
        d = Uuid::new_v4(),
        t = Uuid::new_v4(),
    );
    let listing = parse_list(json.as_bytes()).unwrap();
    assert!(!listing.truncated);
    let names: Vec<&str> = listing.items.iter().map(|i| i.name.as_str()).collect();
    // Solo las de inicio de sesión, vivas y con identificador; por nombre.
    assert_eq!(names, ["Base de datos", "compartida", "web-01"]);
    let web = &listing.items[2];
    assert_eq!(web.id, web_id());
    assert_eq!(web.username, "ana");
    assert_eq!(web.uris, ["ssh://web-01.example", "https://web-01"]);
    assert!(web.totp && web.password && !web.organization);
    let shared = &listing.items[1];
    assert!(shared.organization && !shared.password && !shared.totp);
    assert!(shared.username.is_empty() && shared.uris.is_empty());
    assert!(!listing.items[0].password);
    // Lo que se enseña no lleva la contraseña por ningún lado.
    assert!(!format!("{listing:?}").contains("s3cr3t"));

    // Vacía, con un aviso delante, o lo que no es una lista.
    assert_eq!(parse_list(b"[]").unwrap(), Listing::default());
    assert_eq!(parse_list(b"Syncing...\n[]\n").unwrap(), Listing::default());
    for bad in [
        &b""[..],
        b"{}",
        b"[{\"type\":1}",
        b"[1, 2]",
        b"Vault is locked.",
        b"[{\"login\":\"x\"}]",
    ] {
        assert_eq!(parse_list(bad), Err(BwError::Malformed), "{bad:?}");
    }
    // Un JSON retorcido (muy anidado) no se lleva por delante la pila.
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert_eq!(parse_list(deep.as_bytes()), Err(BwError::Malformed));
}

#[test]
fn huge_listings_are_bounded() {
    let mut json = String::from("[");
    for n in 0..MAX_ITEMS + 10 {
        if n > 0 {
            json.push(',');
        }
        json.push_str(&format!(
            r#"{{"type":1,"id":"{}","name":"equipo {n:05}","login":{{"username":"u","uris":[{}]}}}}"#,
            Uuid::new_v4(),
            (0..40)
                .map(|i| format!(r#"{{"uri":"https://h{i}.example/{}"}}"#, "x".repeat(600)))
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    json.push(']');
    let listing = parse_list(json.as_bytes()).unwrap();
    assert!(listing.truncated);
    assert_eq!(listing.items.len(), MAX_ITEMS);
    let first = &listing.items[0];
    assert_eq!(first.uris.len(), MAX_URIS);
    assert!(first.uris.iter().all(|u| u.chars().count() <= MAX_TEXT));
}

#[test]
fn items_give_password_user_and_totp() {
    let found = parse_item(item_json(web_id(), SECRET).as_bytes(), web_id()).unwrap();
    assert_eq!(found.name, "web-01");
    assert_eq!(found.username, "ana");
    assert_eq!(found.password.as_str(), "s3cr3t-ñ");
    assert!(!found.reprompt && !found.unusable_totp);
    // El código lo calcula GodRemote con la clave en base32…
    let expected = Totp::parse(SECRET).unwrap();
    let totp = found.totp.unwrap();
    assert_eq!(totp.code_at(59), expected.code_at(59));
    assert_eq!(totp.code_at(1_234_567_890).len(), 6);
    // …o con una URI otpauth://, con sus parámetros.
    let uri = format!(
        "otpauth://totp/Ejemplo:ana?secret={SECRET}&issuer=Ejemplo&algorithm=SHA256&digits=8&period=60"
    );
    let found = parse_item(item_json(web_id(), &uri).as_bytes(), web_id()).unwrap();
    let totp = found.totp.unwrap();
    assert_eq!(totp.code_at(1_000).len(), 8);
    assert_eq!(
        totp.code_at(1_000),
        Totp::parse(&uri).unwrap().code_at(1_000)
    );
    assert_ne!(totp.code_at(1_000), expected.code_at(1_000));
    assert_eq!(totp.step_at(119), 1);
    // Una clave de Steam o una que no se entiende: sin TOTP, y se dice.
    for useless in [
        "steam://ABCDEF",
        "esto no es base32 ¿?",
        "otpauth://hotp/x?secret=AB",
    ] {
        let found = parse_item(item_json(web_id(), useless).as_bytes(), web_id()).unwrap();
        assert!(found.totp.is_none() && found.unusable_totp, "{useless}");
        assert_eq!(found.password.as_str(), "s3cr3t-ñ");
    }
    // Sin clave TOTP no hay nada que decir.
    let found = parse_item(item_json(web_id(), "").as_bytes(), web_id()).unwrap();
    assert!(found.totp.is_none() && !found.unusable_totp);
    let bare = format!(r#"{{"type":1,"id":"{}","reprompt":1}}"#, web_id());
    let found = parse_item(bare.as_bytes(), web_id()).unwrap();
    assert!(found.password.is_empty() && found.username.is_empty() && found.name.is_empty());
    assert!(found.reprompt);
}

#[test]
fn items_that_are_not_the_one_asked_for_are_refused() {
    let json = item_json(web_id(), SECRET);
    // Otra entrada de la pedida.
    assert_eq!(
        parse_item(json.as_bytes(), Uuid::new_v4()).err(),
        Some(BwError::Malformed)
    );
    // En la papelera, o que no es de inicio de sesión.
    let trashed = json.replace(
        r#""attachments":[]"#,
        r#""attachments":[],"deletedDate":"2026-11-29T21:13:34.089Z""#,
    );
    assert_eq!(
        parse_item(trashed.as_bytes(), web_id()).err(),
        Some(BwError::InTrash)
    );
    let note = json.replace(r#""type":1"#, r#""type":2"#);
    assert_eq!(
        parse_item(note.as_bytes(), web_id()).err(),
        Some(BwError::NotLogin)
    );
    // Lo que no es una entrada.
    for bad in [&b""[..], b"Not found.", b"[]", b"{\"id\":", b"null"] {
        assert_eq!(
            parse_item(bad, web_id()).err(),
            Some(BwError::Malformed),
            "{bad:?}"
        );
    }
    // Una contraseña desmedida no es una contraseña.
    let huge = json.replace("s3cr3t-ñ", &"x".repeat(MAX_SECRET + 1));
    assert!(
        parse_item(huge.as_bytes(), web_id())
            .unwrap()
            .password
            .is_empty()
    );
}

#[test]
fn errors_are_recognised_and_explained() {
    assert_eq!(
        classify("You are not logged in.", false),
        BwError::NotLoggedIn
    );
    assert_eq!(classify("Vault is locked.\n", false), BwError::Locked);
    assert_eq!(classify("Not found.", false), BwError::NotFound);
    // Lo que imprime `bw unlock` con otra contraseña maestra (2026.11).
    let wrong = "ERROR bitwarden_crypto::keys::master_key: error=The decryption operation \
                 failed\n\nERROR bitwarden_core::client::internal: error=Cryptography error, The \
                 decryption operation failed\n\nCryptography error, The decryption operation failed";
    assert_eq!(classify(wrong, true), BwError::WrongPassword);
    assert_eq!(
        classify("Invalid master password.", true),
        BwError::WrongPassword
    );
    // Fuera de `unlock` es otra cosa: se cuenta tal cual.
    assert_eq!(
        classify(wrong, false),
        BwError::Failed("Cryptography error, The decryption operation failed".into())
    );
    // De una pila de llamadas, la línea que dice qué ha pasado.
    let trace = "FetchError: request to https://x/identity failed, reason: read ECONNRESET\n    \
                 at ClientRequest.<anonymous> (/bw.js:1:2)\n    at process.processTicks (x)\n{\n  \
                 code: 'ECONNRESET'\n}";
    assert_eq!(
        classify(trace, false),
        BwError::Failed("code: 'ECONNRESET'".into())
    );
    let insecure = "Unable to fetch ServerConfig\n    at NodeApiService (/bw.js:1:2)\nError: \
                    Insecure URL not allowed. All URLs must use HTTPS.";
    assert_eq!(
        classify(insecure, false),
        BwError::Failed("Error: Insecure URL not allowed. All URLs must use HTTPS.".into())
    );
    assert!(matches!(classify("", false), BwError::Failed(_)));
    let long = classify(&format!("\u{1b}[31m{}", "e".repeat(5000)), false);
    let BwError::Failed(detail) = long else {
        panic!("{long:?}")
    };
    assert!(detail.chars().count() <= MAX_DETAIL && !detail.contains('\u{1b}'));
    // Los textos van en minúscula, para ir tras dos puntos.
    for error in [
        BwError::NotInstalled("bw".into()),
        BwError::NotLoggedIn,
        BwError::Locked,
        BwError::WrongPassword,
        BwError::Cancelled,
        BwError::NotFound,
        BwError::InTrash,
        BwError::NotLogin,
        BwError::Timeout,
        BwError::TooBig,
        BwError::Malformed,
        BwError::Failed("x".into()),
    ] {
        let text = error.to_string();
        assert!(text.starts_with(|c: char| c.is_lowercase()), "{text}");
    }
    assert!(BwError::NotLoggedIn.to_string().contains("bw login"));
    assert!(
        BwError::NotInstalled("bw".into())
            .to_string()
            .contains("«bw»")
    );
}

#[test]
fn the_master_password_never_goes_in_the_arguments() {
    let args = unlock_args();
    assert_eq!(args, ["unlock", "--raw", "--passwordenv", MASTER_ENV]);
    assert!(!args.iter().any(|a| a.contains(MASTER)));
    assert!(CLEARED_ENV.contains(&"BW_SESSION") && CLEARED_ENV.contains(&MASTER_ENV));
    // La búsqueda va pegada a su opción: un guion delante no la convierte
    // en otra opción.
    assert_eq!(list_args(""), ["list", "items"]);
    assert_eq!(
        list_args(" --session x\n"),
        ["list", "items", "--search=--session x"]
    );
    // La llave de sesión: una palabra en base64.
    assert_eq!(parse_session_key(KEY.as_bytes()).unwrap().as_str(), KEY);
    assert_eq!(
        parse_session_key(format!("{KEY}\n").as_bytes())
            .unwrap()
            .as_str(),
        KEY
    );
    for bad in [
        "",
        "corta",
        "Your vault is now unlocked!",
        &"A".repeat(2000),
        "llave\u{0}con-nulo-0123456789",
    ] {
        assert_eq!(
            parse_session_key(bad.as_bytes()).err(),
            Some(BwError::Malformed),
            "{bad:?}"
        );
    }
}

#[test]
fn the_program_is_found_or_explained() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-esta").join("bw");
    let e = resolve_program(&missing.display().to_string()).unwrap_err();
    assert_eq!(e, BwError::NotInstalled(missing.display().to_string()));
    assert!(matches!(
        resolve_program("un-programa-que-no-existe-en-el-path"),
        Err(BwError::NotInstalled(_))
    ));
    let real = dir.path().join("bw-propio");
    std::fs::write(&real, "").unwrap();
    assert_eq!(resolve_program(&real.display().to_string()).unwrap(), real);
}

// --- Contra un `bw` de mentira -----------------------------------------------

/// Quien está al teclado: contesta, por orden, lo que se le dice (`None` es
/// cancelar) y apunta lo que le preguntan y si se le ofreció guardarlo.
#[cfg(unix)]
struct Human {
    answers: Mutex<Vec<Option<&'static str>>>,
    asked: Mutex<Vec<(String, bool)>>,
    prompts: AtomicUsize,
}

#[cfg(unix)]
impl Human {
    fn new(answers: &[Option<&'static str>]) -> Arc<Self> {
        Arc::new(Self {
            answers: Mutex::new(answers.to_vec()),
            asked: Mutex::new(vec![]),
            prompts: AtomicUsize::new(0),
        })
    }

    fn asked(&self) -> Vec<String> {
        let asked = self.asked.lock().unwrap();
        // Nunca se ofrece guardar la contraseña maestra de Bitwarden.
        assert!(asked.iter().all(|(_, save)| !save), "{asked:?}");
        asked.iter().map(|(message, _)| message.clone()).collect()
    }

    fn prompter(self: &Arc<Self>) -> Prompter {
        let human = self.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(request) = rx.recv() {
                let PromptRequest::Secret {
                    reply,
                    message,
                    allow_save,
                    ..
                } = request
                else {
                    continue;
                };
                human.prompts.fetch_add(1, Ordering::SeqCst);
                human.asked.lock().unwrap().push((message, allow_save));
                let mut answers = human.answers.lock().unwrap();
                let answer = if answers.is_empty() {
                    None
                } else {
                    answers.remove(0)
                };
                let _ = reply.send(answer.map(|value| SecretAnswer {
                    value: value.to_string(),
                    save: false,
                }));
            }
        });
        Prompter::new(tx, Arc::new(|| {}))
    }
}

#[cfg(unix)]
fn quiet(_: String) {}

/// La carpeta de un `bw` de mentira, con una entrada de inicio de sesión.
#[cfg(unix)]
struct FakeBw {
    dir: tempfile::TempDir,
    program: PathBuf,
}

#[cfg(unix)]
impl FakeBw {
    fn new(state: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("bw");
        std::fs::write(&program, include_str!("../../tests/bitwarden/bw-falso.sh")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let fake = Self { dir, program };
        fake.set_state(state);
        fake.write(
            &format!("item-{}.json", web_id()),
            &item_json(web_id(), SECRET),
        );
        fake.write("lista.json", &format!("[{}]", item_json(web_id(), SECRET)));
        fake
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.path().join(name), text).unwrap();
    }

    fn set_state(&self, state: &str) {
        self.write("estado", state);
    }

    fn state(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("estado"))
            .unwrap()
            .trim()
            .to_string()
    }

    /// Las llamadas que ha recibido, una por línea.
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("llamadas"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn store(&self) -> Arc<Store> {
        Arc::new(Store::with_program(self.program.clone(), Limits::default()))
    }
}

#[cfg(unix)]
#[test]
fn unlock_read_and_lock_against_a_fake_bw() {
    let fake = FakeBw::new("locked");
    let store = fake.store();
    assert!(!store.is_unlocked());
    assert_eq!(store.version().unwrap(), "2026.11.1");
    // Bloqueado: sin llave no se lee nada.
    assert_eq!(store.item(web_id()).err(), Some(BwError::Locked));
    assert_eq!(store.search("web").err(), Some(BwError::Locked));
    assert_eq!(store.email(), "ana@example.com");
    // Otra contraseña maestra, o ninguna.
    assert_eq!(store.unlock("mala"), Err(BwError::WrongPassword));
    assert_eq!(store.unlock(""), Err(BwError::WrongPassword));
    assert!(!store.is_unlocked());
    // La buena: queda desbloqueado y se lee.
    store.unlock(MASTER).unwrap();
    assert!(store.is_unlocked());
    assert_eq!(store.status().unwrap().state, VaultState::Unlocked);
    store.sync().unwrap();
    let found = store.item(web_id()).unwrap();
    assert_eq!(found.password.as_str(), "s3cr3t-ñ");
    assert_eq!(found.username, "ana");
    let listing = store.search("web").unwrap();
    assert_eq!(listing.items.len(), 1);
    assert_eq!(store.item(Uuid::new_v4()).err(), Some(BwError::NotFound));
    // Bloquear: se olvida la llave y se ejecuta `bw lock`.
    assert!(store.lock());
    assert!(!store.is_unlocked());
    assert_eq!(fake.state(), "locked");
    assert_eq!(store.item(web_id()).err(), Some(BwError::Locked));
    // Sin haber desbloqueado nada, bloquear no toca el `bw` del usuario.
    let before = fake.calls().len();
    assert!(!store.lock());
    assert_eq!(fake.calls().len(), before);

    let calls = fake.calls();
    // La contraseña maestra nunca va en los argumentos, ni en ningún sitio
    // del registro: solo llega, en su variable, a `bw unlock`.
    assert!(
        calls
            .iter()
            .all(|c| !c.contains(MASTER) && !c.contains("mala"))
    );
    for call in &calls {
        let master = call.contains("|master=si|");
        assert_eq!(master, call.starts_with("unlock "), "{call}");
        assert!(call.ends_with("|nointeraction=true"), "{call}");
    }
    // La llave va en BW_SESSION, nunca en los argumentos (`--session`).
    assert!(calls.iter().all(|c| !c.contains("--session")));
    let with_key: Vec<&String> = calls
        .iter()
        .filter(|c| c.contains(&format!("|session={KEY}|")))
        .collect();
    assert!(with_key.iter().any(|c| c.starts_with("get item ")));
    assert!(
        with_key
            .iter()
            .any(|c| c.starts_with("list items --search=web"))
    );
    assert!(with_key.iter().any(|c| c.starts_with("sync")));
    // `unlock` y `lock` no la llevan.
    assert!(
        calls
            .iter()
            .filter(|c| c.starts_with("unlock ") || c.starts_with("lock"))
            .all(|c| c.contains("|session=|"))
    );
}

#[cfg(unix)]
#[test]
fn a_key_that_stopped_working_is_forgotten() {
    let fake = FakeBw::new("locked");
    let store = fake.store();
    store.unlock(MASTER).unwrap();
    // El usuario bloquea `bw` por su cuenta (o lo desbloquea, que cambia la
    // llave): la de GodRemote deja de valer y se olvida sola.
    fake.set_state("locked");
    assert_eq!(store.item(web_id()).err(), Some(BwError::Locked));
    assert!(!store.is_unlocked());
    store.unlock(MASTER).unwrap();
    fake.set_state("locked");
    assert_eq!(store.status().unwrap().state, VaultState::Locked);
    assert!(!store.is_unlocked());
    // Sin sesión iniciada se dice qué hacer.
    fake.set_state("unauthenticated");
    assert_eq!(store.item(web_id()).err(), Some(BwError::NotLoggedIn));
    assert_eq!(store.unlock(MASTER), Err(BwError::NotLoggedIn));
    assert_eq!(store.search("").err(), Some(BwError::NotLoggedIn));
}

#[cfg(unix)]
#[test]
fn slow_huge_or_missing_programs_are_stopped() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = |name: &str, body: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let limits = Limits {
        quick: Duration::from_millis(500),
        slow: Duration::from_millis(500),
        list_output: 1024 * 1024,
        output: 64 * 1024,
    };
    let slow = Store::with_program(script("lento", "exec sleep 30"), limits);
    let started = Instant::now();
    assert_eq!(slow.status().err(), Some(BwError::Timeout));
    assert!(started.elapsed() < Duration::from_secs(10));
    let huge = Store::with_program(
        script(
            "enorme",
            "head -c 5000000 /dev/zero | tr '\\0' 'x'; sleep 30",
        ),
        limits,
    );
    let started = Instant::now();
    assert_eq!(huge.status().err(), Some(BwError::TooBig));
    assert!(started.elapsed() < Duration::from_secs(10));
    // Un error larguísimo se recorta y no lleva el secreto que se le dio.
    let noisy = Store::with_program(
        script(
            "ruidoso",
            "printf 'clave %s\\n' \"$GODREMOTE_BW_MASTER\" >&2; head -c 200000 /dev/zero | tr \
             '\\0' 'e' >&2; echo >&2; echo 'algo ha ido mal' >&2; exit 1",
        ),
        limits,
    );
    let e = noisy.unlock("mi-maestra-secreta").unwrap_err();
    assert_eq!(e, BwError::Failed("algo ha ido mal".into()));
    let missing = Store::with_program(dir.path().join("no-esta"), limits);
    assert!(matches!(missing.status(), Err(BwError::NotInstalled(_))));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn connecting_asks_the_master_password_once() {
    let fake = FakeBw::new("locked");
    let store = fake.store();
    let reference = BitwardenRef {
        item: web_id(),
        name: "web-01".into(),
        no_totp: false,
    };
    // La primera vez se pregunta (y a la segunda acierta); nunca se ofrece
    // guardarla.
    let human = Human::new(&[Some("mala"), Some(MASTER)]);
    let found = store
        .lookup(&reference, &human.prompter(), &quiet)
        .await
        .unwrap();
    assert_eq!(found.password.as_str(), "s3cr3t-ñ");
    assert!(found.totp.is_some());
    let asked = human.asked();
    assert_eq!(
        asked,
        [
            "Contraseña maestra de Bitwarden (ana@example.com)",
            "Esa no es. Contraseña maestra de Bitwarden (ana@example.com)"
        ]
    );
    // Se sincroniza al desbloquear, y se lee la entrada una sola vez desde
    // entonces.
    let calls = fake.calls();
    let unlocked_at = calls
        .iter()
        .rposition(|c| c.starts_with("unlock "))
        .unwrap();
    let after: Vec<&str> = calls[unlocked_at + 1..]
        .iter()
        .map(|c| c.split('|').next().unwrap())
        .collect();
    assert_eq!(after, ["sync", &format!("get item {}", web_id())]);

    // Desbloqueado, no se pregunta nada: una sola llamada a `bw`.
    let before = fake.calls().len();
    let nobody = Human::new(&[]);
    let session = Session {
        host: "web-01.example".into(),
        bitwarden: Some(reference.clone()),
        ..Default::default()
    };
    let mut creds = Credentials::default();
    let notes = Arc::new(Mutex::new(vec![]));
    let sink = notes.clone();
    let filled = store
        .fill(
            &session,
            &mut creds,
            &nobody.prompter(),
            &move |n: String| sink.lock().unwrap().push(n),
        )
        .await
        .unwrap();
    assert!(nobody.asked().is_empty());
    assert_eq!(fake.calls().len(), before + 1);
    assert_eq!(filled.session.username, "ana");
    assert_eq!(creds.password.as_deref(), Some("s3cr3t-ñ"));
    assert!(creds.totp.is_some() && creds.passphrase.is_none());
    assert!(filled.problem.is_none());
    let notes = notes.lock().unwrap().join("\n");
    assert!(
        notes.contains("Credenciales leídas de Bitwarden («web-01»)"),
        "{notes}"
    );
    assert!(!notes.contains("s3cr3t"), "{notes}");

    // Con clave privada, la contraseña es su passphrase; sin TOTP si se
    // pide, y el usuario del equipo manda.
    let keyed = Session {
        username: "root".into(),
        auth: AuthMethod::Key,
        key_path: "~/.ssh/id".into(),
        bitwarden: Some(BitwardenRef {
            no_totp: true,
            ..reference.clone()
        }),
        ..session.clone()
    };
    let mut creds = Credentials::default();
    let filled = store
        .fill(&keyed, &mut creds, &nobody.prompter(), &quiet)
        .await
        .unwrap();
    assert_eq!(filled.session.username, "root");
    assert_eq!(creds.passphrase.as_deref(), Some("s3cr3t-ñ"));
    assert!(creds.password.is_none() && creds.totp.is_none());
    // Un equipo sin Bitwarden no se toca.
    let plain = Session::default();
    assert!(
        store
            .fill(
                &plain,
                &mut Credentials::default(),
                &nobody.prompter(),
                &quiet
            )
            .await
            .is_none()
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn problems_are_explained_and_the_connection_asks_as_usual() {
    let fake = FakeBw::new("locked");
    let store = fake.store();
    let session = Session {
        protocol: Protocol::Ssh,
        host: "web-01.example".into(),
        bitwarden: Some(BitwardenRef {
            item: web_id(),
            name: "web-01".into(),
            no_totp: false,
        }),
        ..Default::default()
    };
    // No se da la contraseña maestra: se dice por qué, también en la
    // pregunta siguiente (el usuario, que lo ponía Bitwarden).
    let human = Human::new(&[None, Some("ana")]);
    let mut creds = Credentials::default();
    let filled = store
        .fill(&session, &mut creds, &human.prompter(), &quiet)
        .await
        .unwrap();
    assert_eq!(
        filled.problem.as_deref(),
        Some("No se ha podido usar Bitwarden: no se ha dado la contraseña maestra de Bitwarden.")
    );
    let asked = human.asked();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(
        asked[1].starts_with(
            "No se ha podido usar Bitwarden: no se ha dado la contraseña maestra de Bitwarden.\n\n\
             Usuario para web-01.example (no lo indican ni el equipo ni Bitwarden)"
        ),
        "{asked:?}"
    );
    assert_eq!(filled.session.username, "ana");
    assert!(creds.password.is_none() && creds.totp.is_none());

    // Tres contraseñas malas: se desiste.
    let human = Human::new(&[Some("a"), Some("b"), Some("c"), Some(MASTER)]);
    let e = store
        .lookup(
            session.bitwarden.as_ref().unwrap(),
            &human.prompter(),
            &quiet,
        )
        .await
        .err()
        .unwrap();
    assert_eq!(e, "la contraseña maestra de Bitwarden no es correcta");
    assert_eq!(human.asked().len(), 3);

    // La entrada ya no existe.
    store.unlock(MASTER).unwrap();
    std::fs::remove_file(fake.dir.path().join(format!("item-{}.json", web_id()))).unwrap();
    let nobody = Human::new(&[]);
    let e = store
        .lookup(
            session.bitwarden.as_ref().unwrap(),
            &nobody.prompter(),
            &quiet,
        )
        .await
        .err()
        .unwrap();
    assert_eq!(e, "la entrada ya no está en Bitwarden");

    // Una entrada que pide la contraseña maestra cada vez: se vuelve a
    // desbloquear con ella antes de usarla.
    let json = item_json(web_id(), SECRET).replace(r#""reprompt":0"#, r#""reprompt":1"#);
    fake.write(&format!("item-{}.json", web_id()), &json);
    let human = Human::new(&[Some(MASTER)]);
    let found = store
        .lookup(
            session.bitwarden.as_ref().unwrap(),
            &human.prompter(),
            &quiet,
        )
        .await
        .unwrap();
    assert!(found.reprompt);
    let asked = human.asked();
    assert_eq!(
        asked,
        [
            "La entrada «web-01» de Bitwarden pide la contraseña maestra cada vez que se usa.\n\n\
          Contraseña maestra de Bitwarden (ana@example.com)"
        ]
    );
    // Sin dar la contraseña, la entrada no se usa.
    let human = Human::new(&[None]);
    assert!(
        store
            .lookup(
                session.bitwarden.as_ref().unwrap(),
                &human.prompter(),
                &quiet
            )
            .await
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn locking_while_unlocking_keeps_no_key() {
    let fake = FakeBw::new("locked");
    let store = fake.store();
    // Se pide bloquear mientras se desbloquea (el baúl de GodRemote se ha
    // bloqueado justo entonces): la llave que llega no se queda.
    let racing = store.clone();
    let unlocking = std::thread::spawn(move || racing.unlock(MASTER));
    // Espera a que `bw unlock` esté en marcha (deja huella en el registro).
    let deadline = Instant::now() + Duration::from_secs(20);
    while !fake.calls().iter().any(|c| c.starts_with("unlock ")) {
        assert!(Instant::now() < deadline, "no se llamó a bw unlock");
        std::thread::sleep(Duration::from_millis(5));
    }
    store.forget();
    let result = unlocking.join().unwrap();
    // O terminó antes de olvidar (y entonces se olvidó), o después (y no se
    // quedó con la llave, y bloqueó): en los dos casos, nada desbloqueado.
    assert!(
        result.is_ok() || result == Err(BwError::Locked),
        "{result:?}"
    );
    assert!(!store.is_unlocked());
    if result.is_err() {
        assert_eq!(fake.state(), "locked");
    }
}
