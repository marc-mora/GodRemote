//! FTP y FTPS en el explorador de ficheros (solo en la edición completa:
//! la «SSH reforzada» no lleva TLS ni FTP).
//!
//! Se abre en la misma vista de dos paneles que SFTP y con las mismas
//! operaciones, escritas una vez sobre [`crate::sftp::fs::RemoteFs`]. El
//! protocolo está hecho aquí (es acotado): conexión de control con
//! respuestas de varias líneas ([`reply`]), FTPS explícito (`AUTH TLS`) e
//! implícito con el certificado comprobado como en RDP, modo pasivo
//! (`EPSV`, o `PASV` sin hacer caso de la dirección que anuncia: véase
//! [`passive`]), listados `MLSD` o `LIST` ([`list`]) y transferencias con
//! `REST`/`APPE` para reanudar. Funciona directo, por el proxy de salida y
//! a través de saltos SSH: cada canal de datos es otra conexión
//! `direct-tcpip` desde el último salto.
//!
//! No hay modo activo (`PORT`): no pasaría por saltos, proxies ni NAT.

/// Anota un paso del protocolo en la salida de errores si se ha pedido la
/// traza (`GODREMOTE_FTP_TRACE`). Es para depurar: no se traduce, y la
/// contraseña nunca pasa por aquí.
macro_rules! trace {
    ($($arg:tt)*) => {
        if $crate::ftp::tracing() {
            eprintln!("[ftp] {}", format_args!($($arg)*));
        }
    };
}
pub(crate) use trace;

mod conn;
mod fs;
pub mod list;
pub mod passive;
pub mod reply;
mod tls;

use std::sync::{Arc, OnceLock};

use anyhow::{Result, bail};
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;

use self::conn::{Control, Login, Params};
use crate::changed_key;
use crate::i18n::tr;
use crate::model::{FtpSecurity, Session};
use crate::sftp::{Emit, SftpClient, SftpCmd, SftpEvent};
use crate::ssh::{Credentials, Endpoint, Prompter, Route};
use crate::trf;

pub use self::fs::{FtpFs, FtpReader, FtpWriter, MAX_CONNECTIONS};
// Las piezas que usa también el diagnóstico de conexión
// (`crate::diagnostics`), que da los mismos pasos uno a uno.
pub(crate) use self::conn::{Feats, Stream, parse_pwd, reply_code, with_arg};
pub(crate) use self::tls::{TlsSetup, describe as certificate_problem};

/// Intentos con una contraseña equivocada antes de rendirse.
const MAX_PASSWORD_ATTEMPTS: u32 = 3;
/// Contraseña de las entradas anónimas (por costumbre, algo que parezca un
/// correo).
pub(crate) const ANONYMOUS_PASSWORD: &str = "anonymous@";

fn tracing() -> bool {
    static TRACE: OnceLock<bool> = OnceLock::new();
    *TRACE.get_or_init(|| std::env::var_os("GODREMOTE_FTP_TRACE").is_some_and(|v| !v.is_empty()))
}

/// Usuario con el que se entra: el de la sesión, o `anonymous`.
pub fn is_anonymous(session: &Session) -> bool {
    session.ftp.anonymous || session.username.trim().is_empty()
}

/// Abre en segundo plano una sesión FTP para el explorador. `password` es
/// la del baúl (si no hay, se pregunta) y `via`, el último salto SSH.
pub fn spawn(
    rt: &tokio::runtime::Handle,
    session: Session,
    password: Option<String>,
    via: Option<Endpoint>,
    prompter: Prompter,
) -> SftpClient {
    // (Los de sus saltos.)
    let algorithms = Default::default();
    let task_prompter = prompter.noting(&algorithms);
    let client = crate::sftp::spawn_with(rt, prompter, move |cmd_rx, emit| async move {
        run(session, password, via, task_prompter, cmd_rx, emit).await
    });
    SftpClient {
        algorithms,
        ..client
    }
}

async fn run(
    session: Session,
    password: Option<String>,
    via: Option<Endpoint>,
    prompter: Prompter,
    cmd_rx: mpsc::UnboundedReceiver<SftpCmd>,
    emit: Emit,
) -> Result<()> {
    let status = {
        let emit = emit.clone();
        move |s: String| emit(SftpEvent::Status(s))
    };
    // La contraseña (y el usuario) pueden salir de KeePass.
    let mut creds = Credentials {
        password,
        ..Default::default()
    };
    let keepass = crate::keepass::fill(&session, &mut creds, &prompter, &status).await;
    let (session, prompter) = match keepass {
        // El usuario lo ponía la entrada (o se ha preguntado): sin él no se
        // entra como `anonymous` a escondidas.
        Some(filled) if crate::keepass::needs_user(&filled.session) => {
            bail!(
                "{}",
                tr("Falta el usuario: no lo indican ni el equipo ni la entrada")
            )
        }
        Some(filled) => (filled.session, filled.prompter),
        None => (session, prompter),
    };
    let (route, to_save) = Route::establish(via.as_ref(), &prompter, &status).await?;
    let route = Arc::new(
        route
            .without_proxy(session.bypass_proxy)
            .with_keepalive(crate::keepalive::for_session(&session)),
    );
    if !to_save.is_empty() {
        emit(SftpEvent::SaveSecrets(to_save));
    }

    let security = session.ftp.security;
    let params = Params {
        host: session.host.trim().to_string(),
        port: session.port,
        security,
        bypass_proxy: session.bypass_proxy,
    };
    // El usuario lo ponía una credencial del baúl que no se ha podido leer:
    // se pregunta (y sin él no se entra como `anonymous` a escondidas).
    let session = match crate::credentials::ask_username(&session, &prompter).await {
        Some(asked) => asked,
        None => session,
    };
    if session.credential.is_some() && !session.ftp.anonymous && session.username.trim().is_empty()
    {
        bail!(
            "{}",
            tr("Falta el usuario: no lo indican ni el equipo ni la entrada")
        );
    }
    let anonymous = is_anonymous(&session);
    let user = if anonymous {
        "anonymous".to_string()
    } else {
        session.username.trim().to_string()
    };

    // Sin cifrar: antes de nada (y de enviar la contraseña), se avisa.
    if security == FtpSecurity::Plain && !anonymous && !session.ftp.plain_ok {
        let (reply, answer) = oneshot::channel();
        emit(SftpEvent::PlainWarning {
            host: params.host.clone(),
            reply,
        });
        if !answer.await.unwrap_or(false) {
            bail!(
                "{}",
                tr("Cancelado: la contraseña no se ha enviado sin cifrar")
            );
        }
    }

    let login = FirstLogin {
        session: &session,
        params: &params,
        route: &route,
        prompter: &prompter,
        status: &status,
        user: &user,
        can_save: session.can_save_secrets(),
    };
    let (first, password, save) = login.run(anonymous, creds.password).await?;
    if save {
        emit(SftpEvent::SaveSecrets(vec![(
            session.password_key(),
            password.to_string(),
        )]));
    }

    let fs = Arc::new(fs::FtpFs::new(fs::Opened {
        params,
        route,
        prompter,
        user,
        password,
        first,
        emit: emit.clone(),
    }));
    emit(SftpEvent::Features(fs.features()));
    crate::sftp::serve(fs.clone(), None, cmd_rx, emit).await;
    fs.close().await;
    Ok(())
}

/// La primera conexión: es la que pregunta (certificado, contraseña).
struct FirstLogin<'a> {
    session: &'a Session,
    params: &'a Params,
    route: &'a Arc<Route>,
    prompter: &'a Prompter,
    status: &'a (dyn Fn(String) + Send + Sync),
    user: &'a str,
    /// Se puede ofrecer guardar la contraseña que se teclee (véase
    /// [`Session::can_save_secrets`]).
    can_save: bool,
}

impl FirstLogin<'_> {
    /// Abre una conexión. Si el servidor no enseña el certificado guardado,
    /// se pregunta con ella ya cerrada y, si se sustituye, se abre otra.
    async fn open(&self) -> Result<(Control, bool)> {
        loop {
            match Control::open(self.params, self.route.clone(), self.prompter, self.status).await {
                Ok(opened) => return Ok(opened),
                Err(e) => {
                    changed_key::settle(e, self.session, false, self.prompter, self.status).await?;
                }
            }
        }
    }

    /// Conecta y entra. Devuelve la conexión, la contraseña que ha valido y
    /// si el usuario pidió guardarla.
    async fn run(
        &self,
        anonymous: bool,
        stored: Option<String>,
    ) -> Result<(Control, Zeroizing<String>, bool)> {
        let host = self.params.host.as_str();
        let port = self.params.port;
        let user = self.user;
        (self.status)(if self.params.security == FtpSecurity::Plain {
            trf!(
                "Conectando a {host}:{port} por FTP (sin cifrar)…",
                host,
                port
            )
        } else {
            trf!("Conectando a {host}:{port} por FTPS…", host, port)
        });
        let mut password = match (anonymous, stored) {
            (true, _) => Some(Zeroizing::new(ANONYMOUS_PASSWORD.to_string())),
            (false, stored) => stored.map(Zeroizing::new),
        };
        let mut rejected: Option<String> = None;
        for _ in 0..MAX_PASSWORD_ATTEMPTS {
            // Primero el servidor (y su certificado) y después la
            // contraseña, como en SSH.
            let (mut control, mut asked) = self.open().await?;
            let mut save = false;
            let pass = match password.take() {
                Some(pass) => pass,
                None => {
                    let message = match &rejected {
                        None => trf!("Contraseña FTP de {user}@{host}", user, host),
                        Some(reason) => trf!(
                            "El servidor no la ha aceptado ({reason}). Contraseña FTP de \
                             {user}@{host}",
                            reason,
                            user,
                            host
                        ),
                    };
                    (self.status)(tr("Esperando tu respuesta…").to_string());
                    let Some(answer) = self
                        .prompter
                        .secret("FTP", &message, false, self.can_save)
                        .await
                    else {
                        control.quit().await;
                        bail!("{}", tr("Autenticación cancelada"));
                    };
                    asked = true;
                    save = answer.save && self.can_save;
                    Zeroizing::new(answer.value)
                }
            };
            if asked {
                // El usuario ha podido tardar más de lo que el servidor
                // espera: se empieza de nuevo (ya sin preguntar).
                control.quit().await;
                (control, _) = self.open().await?;
            }
            (self.status)(tr("Autenticando…").to_string());
            match control.login(user, &pass).await? {
                Login::Done => {
                    if !anonymous && let Some(typed) = &self.session.secrets {
                        typed.accepted(&pass);
                    }
                    control.setup().await?;
                    return Ok((control, pass, save && !anonymous));
                }
                Login::Rejected(reply) if anonymous => bail!(
                    "{}",
                    trf!(
                        "El servidor no admite la entrada anónima: {reply}",
                        reply = reply.quote()
                    )
                ),
                Login::Rejected(reply) => {
                    control.quit().await;
                    rejected = Some(reply.quote());
                }
            }
        }
        bail!(
            "{}",
            trf!(
                "No se ha podido entrar en {host} como {user}: {reason}",
                host,
                user,
                reason = rejected.unwrap_or_default()
            )
        )
    }
}
