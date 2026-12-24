//! Autenticación por contraseña y keyboard-interactive contra un servidor
//! SSH mínimo en el propio proceso (no necesita usuarios del sistema).

mod common;

use std::sync::Arc;

use common::{answers, prompter};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{self, Credentials, Refusal};
use godremote::temporary::Secrets;
use russh::server::{Auth, Response, Server as _};
use russh::{MethodKind, MethodSet};

const PASSWORD: &str = "c0ntraseña-buena";
const OTP: &str = "123456";
/// Con esta, el servidor corta la conexión en vez de contestar, y con la otra
/// solo si se le manda por keyboard-interactive.
const CUT: &str = "corta";
const CUT_LATER: &str = "corta luego";

#[derive(Clone)]
struct TestServer {
    /// Si es `false`, el servidor solo admite keyboard-interactive.
    allow_password: bool,
}

impl russh::server::Server for TestServer {
    type Handler = TestServer;
    fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
        self.clone()
    }
}

impl russh::server::Handler for TestServer {
    type Error = anyhow::Error;

    /// Vale cualquier clave, y después hace falta la contraseña.
    async fn auth_publickey(
        &mut self,
        _user: &str,
        _key: russh::server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(Auth::Reject {
            proceed_with_methods: Some(MethodSet::from(&[MethodKind::Password][..])),
            partial_success: true,
        })
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        anyhow::ensure!(password != CUT, "se corta");
        if !self.allow_password {
            return Ok(Auth::Reject {
                proceed_with_methods: Some(MethodSet::from(&[MethodKind::KeyboardInteractive][..])),
                partial_success: false,
            });
        }
        Ok(if user == "ana" && password == PASSWORD {
            Auth::Accept
        } else {
            // Como OpenSSH: tras un fallo se puede volver a intentar.
            Auth::Reject {
                proceed_with_methods: Some(MethodSet::from(&[MethodKind::Password][..])),
                partial_success: false,
            }
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _submethods: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let Some(response) = response else {
            return Ok(Auth::Partial {
                name: "Acceso".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false), ("Código: ".into(), true)].into(),
            });
        };
        let got: Vec<String> = response
            .map(|b| String::from_utf8_lossy(&b).to_string())
            .collect();
        anyhow::ensure!(got[0] != CUT_LATER, "se corta");
        Ok(if user == "ana" && got == [PASSWORD, OTP] {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }
}

/// Arranca el servidor de prueba con los métodos indicados; devuelve el puerto.
async fn start(methods: &[MethodKind]) -> u16 {
    let allow_password = methods.contains(&MethodKind::Password);
    let config = Arc::new(russh::server::Config {
        methods: MethodSet::from(methods),
        auth_rejection_time: std::time::Duration::from_millis(10),
        auth_rejection_time_initial: Some(std::time::Duration::ZERO),
        keys: vec![
            russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
                .unwrap(),
        ],
        ..Default::default()
    });
    let socket = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = socket.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut server = TestServer { allow_password };
        let _ = server.run_on_socket(config, &socket).await;
    });
    port
}

fn session(port: u16) -> Session {
    Session {
        host: "127.0.0.1".into(),
        port,
        username: "ana".into(),
        auth: AuthMethod::Password,
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn password_and_keyboard_interactive() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: único test de este binario.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let quiet = |_: String| {};

    // --- Servidor con contraseña ---------------------------------------
    let s = session(start(&[MethodKind::Password]).await);

    // Incorrecta y luego correcta: se pregunta dos veces y solo se guarda la buena.
    let a = answers(true, &["mala", PASSWORD]);
    let ok = ssh::connect(&s, Credentials::default(), &prompter(a.clone()), &quiet)
        .await
        .expect("contraseña correcta al segundo intento");
    assert_eq!(a.secrets_asked(), 2);
    assert_eq!(a.hosts(), 1);
    assert_eq!(ok.to_save, vec![(s.password_key(), PASSWORD.to_string())]);
    assert!(a.messages.lock().unwrap()[1].contains("incorrecta"));

    // Con la contraseña del baúl no se pregunta nada (ni el host, ya conocido).
    let a = answers(false, &[]);
    let creds = Credentials {
        password: Some(PASSWORD.into()),
        ..Default::default()
    };
    let ok = ssh::connect(&s, creds, &prompter(a.clone()), &quiet)
        .await
        .expect("contraseña guardada");
    assert_eq!((a.secrets_asked(), a.hosts()), (0, 0));
    assert!(ok.to_save.is_empty());

    // Contraseña guardada obsoleta: se pide una nueva.
    let a = answers(false, &[PASSWORD]);
    let creds = Credentials {
        password: Some("antigua".into()),
        ..Default::default()
    };
    let ok = ssh::connect(&s, creds, &prompter(a.clone()), &quiet)
        .await
        .expect("contraseña nueva tras fallar la guardada");
    assert_eq!(a.secrets_asked(), 1);
    assert_eq!(ok.to_save.len(), 1);

    // Una conexión temporal con la contraseña mal escrita: se corrige al
    // preguntarla, y al reconectar ya no se manda la mala. No va al baúl.
    let mut typed = Secrets::default();
    typed.password = "mal escrita".into();
    let temporary = Session {
        temporary: true,
        secrets: typed.held(),
        ..s.clone()
    };
    for (answers_given, asked) in [(&[PASSWORD][..], 1), (&[][..], 0)] {
        let a = answers(false, answers_given);
        let creds = Credentials {
            password: temporary.secrets.as_ref().map(|typed| typed.password()),
            ..Default::default()
        };
        let ok = ssh::connect(&temporary, creds, &prompter(a.clone()), &quiet)
            .await
            .expect("conexión temporal");
        assert_eq!(a.secrets_asked(), asked);
        assert!(ok.to_save.is_empty());
    }

    // Tres fallos -> error, nada que guardar.
    let a = answers(false, &["a", "b", "c"]);
    let err = ssh::connect(&s, Credentials::default(), &prompter(a.clone()), &quiet)
        .await
        .err()
        .expect("debe fallar");
    assert!(
        format!("{err:#}").contains("contraseña incorrecta"),
        "{err:#}"
    );
    assert_eq!(a.secrets_asked(), 3);

    // Cancelar el diálogo aborta la conexión.
    let a = answers(false, &[]);
    let err = ssh::connect(&s, Credentials::default(), &prompter(a.clone()), &quiet)
        .await
        .err()
        .expect("debe fallar");
    assert!(format!("{err:#}").contains("cancelada"), "{err:#}");

    // --- Servidor solo keyboard-interactive (contraseña + código) -------
    let s = session(start(&[MethodKind::KeyboardInteractive]).await);
    // La contraseña guardada rellena el campo oculto; el código se pregunta.
    let a = answers(true, &[OTP]);
    let creds = Credentials {
        password: Some(PASSWORD.into()),
        ..Default::default()
    };
    ssh::connect(&s, creds, &prompter(a.clone()), &quiet)
        .await
        .expect("keyboard-interactive");
    assert_eq!(a.secrets_asked(), 1);
    assert!(a.messages.lock().unwrap()[0].contains("Código"));

    // --- Sin nadie que conteste (un fichero vigilado, una copia) ----------
    // Solo cuenta como rechazado lo guardado que se ha enviado y no ha valido;
    // que falte una contraseña o un código, no. Si se corta al enviarlo, quizá:
    // es lo que hace un servidor al pasarse de intentos.
    let plain = session(start(&[MethodKind::Password]).await);
    let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
    let with_key = Session {
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        ..session(start(&[MethodKind::PublicKey, MethodKind::Password]).await)
    };
    for (server, password, code, asked, refusal) in [
        (&plain, Some("antigua"), &[][..], 1, Refusal::Yes),
        (&plain, None, &[], 1, Refusal::No),
        (&plain, Some(CUT), &[], 0, Refusal::Maybe),
        (&s, Some(PASSWORD), &[], 1, Refusal::No),
        (&s, None, &[], 1, Refusal::No),
        (&s, Some(CUT_LATER), &[OTP], 1, Refusal::Maybe),
        (&with_key, Some("antigua"), &[], 1, Refusal::Yes),
        (&with_key, Some(CUT), &[], 1, Refusal::Maybe),
    ] {
        let a = answers(true, code);
        let alone = prompter(a.clone());
        let creds = Credentials {
            password: password.map(Into::into),
            ..Default::default()
        };
        let result = ssh::connect(server, creds, &alone, &quiet).await;
        assert!(
            result.is_err() && a.secrets_asked() == asked,
            "{password:?}"
        );
        assert_eq!(alone.refusal(), refusal, "{password:?}");
    }
}
