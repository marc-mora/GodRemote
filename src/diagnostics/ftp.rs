//! FTP y FTPS en el diagnóstico de conexión (solo en la edición completa):
//! el saludo, el cifrado (`AUTH TLS`, o TLS desde el primer byte), el
//! certificado, lo que el servidor sabe hacer (`FEAT`) y, si se pide, la
//! autenticación, la carpeta inicial y un canal de datos en modo pasivo con
//! el listado de esa carpeta.
//!
//! Usa las piezas del explorador ([`crate::ftp`]): la lectura acotada de las
//! respuestas, la configuración TLS (que apunta lo que dicen las autoridades
//! y reanuda la sesión en los canales de datos), el modo pasivo que nunca
//! conecta con una dirección ajena, `FEAT`, `PWD` y el listado. Pero cada
//! paso va por separado, para poder decir dónde falla, y nada se guarda sin
//! permiso: un certificado nuevo vale solo para el diagnóstico salvo que se
//! pruebe la autenticación y el usuario lo acepte (como las claves SSH), y
//! sin cifrar la contraseña no se envía salvo que el usuario ya lo aceptara
//! para ese equipo (como al conectar).

use std::net::IpAddr;
use std::time::Duration;

use anyhow::{Result, anyhow};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::{HandshakeKind, ProtocolVersion};
use zeroize::Zeroizing;

use super::network::{Handle, Reached, Way, printable};
use super::{Done, Kind, Plan, Recorder, Status, is_anonymous_ftp, v};
use crate::ftp::list::parse_listing;
use crate::ftp::passive;
use crate::ftp::reply::{self, Reply};
use crate::ftp::{Feats, Stream, TlsSetup};
use crate::i18n::tr;
use crate::model::{FtpSecurity, Session};
use crate::sftp::fs::Kind as EntryKind;
use crate::ssh::{NetStream, Prompter};
use crate::trf;
use crate::trust::{self, TrustStatus};

/// Lo que se espera al saludo y a cada respuesta.
const REPLY_TIMEOUT: Duration = Duration::from_secs(15);
const TLS_TIMEOUT: Duration = Duration::from_secs(15);
/// Lo que se espera al listado entero.
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
/// Mientras se le pregunta al usuario (certificado nuevo, contraseña…).
const ASK_TIMEOUT: Duration = Duration::from_secs(600);
/// Lo que se lee como mucho del listado de prueba.
const LIST_LIMIT: usize = 4 * 1024 * 1024;
/// Nombres del listado que se enseñan (como texto del servidor: no van al
/// informe cuando se ocultan nombres).
const SHOWN_NAMES: usize = 5;

fn no_answer() -> anyhow::Error {
    anyhow!(
        "{}",
        trf!(
            "El servidor no ha contestado en {secs} s",
            secs = REPLY_TIMEOUT.as_secs()
        )
    )
}

/// La conexión de control, en claro o cifrada.
struct Control {
    io: BufReader<Stream>,
}

impl Control {
    async fn read(&mut self) -> Result<Reply> {
        tokio::time::timeout(REPLY_TIMEOUT, reply::read_reply(&mut self.io))
            .await
            .map_err(|_| no_answer())?
    }

    async fn send(&mut self, line: &str) -> Result<()> {
        let stream = self.io.get_mut();
        tokio::time::timeout(REPLY_TIMEOUT, async {
            stream.write_all(line.as_bytes()).await?;
            stream.write_all(b"\r\n").await?;
            stream.flush().await
        })
        .await
        .map_err(|_| no_answer())??;
        Ok(())
    }

    async fn cmd(&mut self, line: &str) -> Result<Reply> {
        self.send(line).await?;
        self.read().await
    }

    /// Se despide (sin esperar mucho).
    async fn quit(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), self.cmd("QUIT")).await;
        let _ = self.io.get_mut().shutdown().await;
    }
}

/// Un paso que falla con lo que dijo el servidor (o el error).
fn failed(line: impl Into<String>) -> Done {
    Done::new(Status::Fail).line(line)
}

/// Lo que se acordó en una negociación TLS: versión y cifrado.
fn agreed(tls: &TlsStream<NetStream>) -> String {
    let conn = tls.get_ref().1;
    let version = match conn.protocol_version() {
        Some(ProtocolVersion::TLSv1_3) => "TLS 1.3".to_string(),
        Some(ProtocolVersion::TLSv1_2) => "TLS 1.2".to_string(),
        Some(other) => format!("{other:?}"),
        None => "?".to_string(),
    };
    let agreed = match conn.negotiated_cipher_suite() {
        Some(suite) => format!("{version} · {:?}", suite.suite()),
        None => version,
    };
    trf!("Acordado: {agreed}", agreed)
}

/// El certificado del primer eslabón de la cadena.
fn leaf(tls: &TlsStream<NetStream>) -> Option<Vec<u8>> {
    tls.get_ref()
        .1
        .peer_certificates()
        .and_then(|chain| chain.first())
        .map(|cert| cert.as_ref().to_vec())
}

/// FTP y FTPS: los pasos, uno tras otro, hasta el primero que no deja
/// seguir.
pub(in crate::diagnostics) async fn ftp(
    reached: Reached,
    session: &Session,
    hop: Option<&Handle>,
    plan: &Plan,
    prompter: &Prompter,
    rec: &Recorder,
) {
    let Reached { stream, way, peer } = reached;
    let security = session.ftp.security;
    let anonymous = is_anonymous_ftp(session);
    // Sin cifrar, la contraseña solo se envía si el usuario ya lo aceptó
    // para este equipo («No volver a avisar»), como al conectar.
    let password_blocked = security == FtpSecurity::Plain && !anonymous && !session.ftp.plain_ok;
    let login = plan.test_auth && !password_blocked;

    // La contraseña y el usuario pueden salir de KeePass o de Bitwarden,
    // como al conectar. Solo hace falta si se va a entrar.
    let mut creds = plan.creds.clone();
    let quiet = |_: String| {};
    let filled = if login && !anonymous {
        crate::keepass::fill(session, &mut creds, prompter, &quiet).await
    } else {
        None
    };
    let (session, prompter) = match &filled {
        Some(filled) => {
            rec.private(Kind::User, &filled.session.username);
            (&filled.session, &filled.prompter)
        }
        None => (session, prompter),
    };

    let tls = match security {
        FtpSecurity::Plain => None,
        _ => match TlsSetup::new(&session.host, peer) {
            Ok(setup) => Some(setup),
            Err(e) => {
                rec.note(tr("Cifrado"), failed(v(format!("{e:#}"))));
                return;
            }
        },
    };

    // --- FTPS implícito: TLS antes de nada ----------------------------------
    let mut cert = None;
    let stream = match (&tls, security) {
        (Some(setup), FtpSecurity::Implicit) => {
            let open = rec.begin(tr("TLS (FTPS implícito)"));
            let hint = (
                tr("El servidor no negocia TLS nada más conectar."),
                tr(
                    "Comprueba el puerto (el de FTPS implícito suele ser el 990). Si el servidor \
                     escucha en el 21, prueba «FTPS explícito (AUTH TLS)».",
                ),
            );
            let secured = match tokio::time::timeout(TLS_TIMEOUT, setup.connect(stream)).await {
                Ok(Ok(secured)) => secured,
                Ok(Err(e)) => {
                    rec.end(open, failed(v(format!("{e:#}"))).hint(hint.0, hint.1));
                    return;
                }
                Err(_) => {
                    rec.end(
                        open,
                        failed(trf!(
                            "El servidor no ha contestado en {secs} s",
                            secs = TLS_TIMEOUT.as_secs()
                        ))
                        .hint(hint.0, hint.1),
                    );
                    return;
                }
            };
            rec.end(open, Done::new(Status::Ok).line(agreed(&secured)));
            match certificate(&secured, setup, session, plan, prompter, rec).await {
                Some(der) => cert = Some(der),
                None => return,
            }
            Stream::Tls(Box::new(secured))
        }
        _ => Stream::Plain(Box::new(stream)),
    };
    let mut control = Control {
        io: BufReader::new(stream),
    };

    // --- Saludo ---------------------------------------------------------------
    if !greeting(&mut control, security, rec).await {
        control.quit().await;
        return;
    }

    // --- FTPS explícito: AUTH TLS -------------------------------------------
    match (&tls, security) {
        (Some(setup), FtpSecurity::Explicit) => {
            let Some((secured, der)) =
                auth_tls(&mut control, setup, session, plan, prompter, rec).await
            else {
                return;
            };
            cert = Some(der);
            control.io = BufReader::new(Stream::Tls(Box::new(secured)));
        }
        _ if security == FtpSecurity::Plain => {
            rec.note(
                tr("Cifrado"),
                if anonymous {
                    Done::new(Status::Info).line(tr(
                        "Sin cifrar (entrada anónima: no se envía ninguna contraseña)",
                    ))
                } else {
                    Done::new(Status::Warn)
                        .line(tr(
                            "Sin cifrar: la contraseña y los ficheros viajan en claro",
                        ))
                        .hint(
                            tr(
                                "Cualquiera que vea el tráfico (la wifi, la red de la oficina, un \
                                 proveedor…) puede leer la contraseña y los ficheros.",
                            ),
                            tr(
                                "Si el servidor admite TLS, elige «FTPS explícito (AUTH TLS)» en \
                                 la ficha del equipo; si no, úsalo solo en redes de confianza.",
                            ),
                        )
                },
            );
        }
        _ => {}
    }

    // --- Canales de datos cifrados ------------------------------------------
    if tls.is_some() && !protect_data(&mut control, rec).await {
        control.quit().await;
        return;
    }

    // --- Lo que sabe hacer ----------------------------------------------------
    let mut feats = Feats::default();
    let mut feat_later = false;
    match features(&mut control, false, rec).await {
        Some(Some(found)) => feats = found,
        Some(None) => feat_later = true,
        None => {
            control.quit().await;
            return;
        }
    }

    // --- Autenticación --------------------------------------------------------
    let data_title = tr("Canal de datos (modo pasivo)");
    if !plan.test_auth || password_blocked {
        let line = if password_blocked && plan.test_auth {
            tr(
                "No se ha enviado la contraseña: viajaría en claro. Al conectar se avisa antes de \
                 enviarla; si allí eliges «No volver a avisar para este equipo», el diagnóstico \
                 también la probará.",
            )
        } else {
            tr("No se ha probado: marca «Probar también la autenticación» para probarla")
        };
        rec.note(tr("Autenticación"), Done::new(Status::Skipped).line(line));
        rec.note(
            data_title,
            Done::new(Status::Skipped).line(tr("Sin entrar no se puede abrir un canal de datos")),
        );
        control.quit().await;
        return;
    }
    let problem = filled.as_ref().and_then(|f| f.problem.clone());
    let pass = creds.password.take().map(Zeroizing::new);
    if !authenticate(
        &mut control,
        session,
        anonymous,
        pass,
        problem,
        prompter,
        rec,
    )
    .await
    {
        control.quit().await;
        return;
    }
    if feat_later {
        match features(&mut control, true, rec).await {
            Some(Some(found)) => feats = found,
            Some(None) => {}
            None => {
                control.quit().await;
                return;
            }
        }
    }

    // --- Carpeta inicial y canal de datos -----------------------------------
    home(&mut control, rec).await;
    let data = Data {
        session,
        way: &way,
        hop,
        peer,
        tls: tls.as_ref(),
        cert: cert.as_deref(),
    };
    data.list(&mut control, feats, rec).await;
    control.quit().await;
}

/// El saludo del servidor (`220`). `false` si no se puede seguir.
async fn greeting(control: &mut Control, security: FtpSecurity, rec: &Recorder) -> bool {
    let open = rec.begin(tr("Saludo FTP"));
    let silent = (
        tr(
            "La conexión se abre, pero el servidor no saluda: quizá en ese puerto no hay un \
             servidor FTP, o espera TLS desde el primer momento (FTPS implícito).",
        ),
        if security == FtpSecurity::Explicit {
            tr(
                "Comprueba el puerto (el de FTP suele ser el 21). Si es el 990, elige «FTPS \
                 implícito (puerto 990)».",
            )
        } else {
            tr("Comprueba el puerto (el de FTP suele ser el 21).")
        },
    );
    // Lo primero que llega, sin consumirlo: ¿tiene pinta de FTP?
    let first = match tokio::time::timeout(REPLY_TIMEOUT, control.io.fill_buf()).await {
        Ok(Ok(bytes)) => bytes.to_vec(),
        Ok(Err(e)) => {
            rec.end(open, failed(v(e)));
            return false;
        }
        Err(_) => {
            rec.end(
                open,
                failed(trf!(
                    "El servidor no ha enviado nada en {secs} s",
                    secs = REPLY_TIMEOUT.as_secs()
                ))
                .hint(silent.0, silent.1),
            );
            return false;
        }
    };
    if first.is_empty() {
        rec.end(
            open,
            failed(tr("El servidor ha cerrado la conexión nada más abrirla")).hint(
                tr(
                    "El servidor no acepta conexiones de este equipo (TCP Wrappers, un límite de \
                     conexiones…) o el servicio está fallando.",
                ),
                tr("Mira el registro del servidor."),
            ),
        );
        return false;
    }
    if !(first.len() >= 3 && first[..3].iter().all(u8::is_ascii_digit)) {
        rec.end(
            open,
            failed(tr("Lo que contesta no es un servidor FTP"))
                .server([printable(&first[..first.len().min(120)], 120)])
                .hint(
                    tr("En ese puerto hay otro servicio, no un servidor FTP."),
                    tr(
                        "Comprueba el puerto (el de FTP suele ser el 21, y el de FTPS implícito, \
                         el 990).",
                    ),
                ),
        );
        return false;
    }
    let mut reply = match control.read().await {
        Ok(reply) => reply,
        Err(e) => {
            rec.end(open, failed(v(format!("{e:#}"))));
            return false;
        }
    };
    // «120»: listo dentro de un rato.
    if reply.code == 120 {
        reply = match control.read().await {
            Ok(reply) => reply,
            Err(e) => {
                rec.end(open, failed(v(format!("{e:#}"))));
                return false;
            }
        };
    }
    let text: Vec<String> = reply
        .lines
        .iter()
        .map(|line| printable(line.as_bytes(), 200))
        .filter(|line| !line.is_empty())
        .take(10)
        .collect();
    if reply.code != 220 {
        rec.end(
            open,
            failed(trf!(
                "El servidor no acepta la conexión (código {code})",
                code = reply.code
            ))
            .server(text)
            .hint(
                tr(
                    "El servidor está lleno o no acepta conexiones de este equipo ahora (límite \
                     de conexiones, o de conexiones por dirección…).",
                ),
                tr("Espera un poco o revisa los límites del servidor."),
            ),
        );
        return false;
    }
    rec.end(
        open,
        Done::new(Status::Ok)
            .line(tr("El servidor saluda (220)"))
            .server(text),
    );
    true
}

/// FTPS explícito: `AUTH TLS` y la negociación, y después el certificado.
/// `None` si no se puede seguir.
async fn auth_tls(
    control: &mut Control,
    setup: &TlsSetup,
    session: &Session,
    plan: &Plan,
    prompter: &Prompter,
    rec: &Recorder,
) -> Option<(TlsStream<NetStream>, Vec<u8>)> {
    let open = rec.begin(tr("Cifrado (AUTH TLS)"));
    let reply = match control.cmd("AUTH TLS").await {
        Ok(reply) => reply,
        Err(e) => {
            rec.end(open, failed(v(format!("{e:#}"))));
            return None;
        }
    };
    if reply.code != 234 {
        rec.end(
            open,
            failed(trf!(
                "El servidor no acepta AUTH TLS: {reply}",
                reply = v(reply.quote())
            ))
            .hint(
                tr(
                    "El servidor no ofrece FTPS explícito: con él, la contraseña y los ficheros \
                     viajarían en claro.",
                ),
                tr(
                    "No cambies el equipo a «Sin cifrar» si la red no es de confianza: pide al \
                     administrador que active TLS en el servidor, o prueba «FTPS implícito \
                     (puerto 990)» si lo tiene.",
                ),
            ),
        );
        return None;
    }
    // Lo que llegue antes de cifrar sería texto colado por un intermediario.
    if !control.io.buffer().is_empty() {
        rec.end(
            open,
            failed(tr(
                "El servidor envió datos inesperados antes de la negociación TLS",
            )),
        );
        return None;
    }
    let Stream::Plain(plain) = std::mem::replace(control.io.get_mut(), Stream::Closed) else {
        rec.end(open, failed(tr("La conexión ya estaba cifrada")));
        return None;
    };
    let secured = match tokio::time::timeout(TLS_TIMEOUT, setup.connect(*plain)).await {
        Ok(Ok(secured)) => secured,
        Ok(Err(e)) => {
            rec.end(
                open,
                failed(v(format!("{e:#}"))).hint(
                    tr("El servidor ha aceptado AUTH TLS, pero la negociación TLS no ha terminado."),
                    tr(
                        "Comprueba la configuración TLS del servidor (su certificado y que admita \
                         TLS 1.2 o posterior).",
                    ),
                ),
            );
            return None;
        }
        Err(_) => {
            rec.end(
                open,
                failed(trf!(
                    "El servidor no ha contestado en {secs} s",
                    secs = TLS_TIMEOUT.as_secs()
                )),
            );
            return None;
        }
    };
    rec.end(
        open,
        Done::new(Status::Ok)
            .line(tr("El servidor acepta AUTH TLS (234)"))
            .line(agreed(&secured)),
    );
    let der = certificate(&secured, setup, session, plan, prompter, rec).await?;
    Some((secured, der))
}

/// El certificado del servidor: firmado por una autoridad conocida para ese
/// nombre o, si no, su huella frente a la guardada (como en RDP). Una
/// huella nueva solo se guarda si se prueba la autenticación y el usuario
/// la acepta (como las claves SSH); si no, vale solo para este diagnóstico.
/// `None` si no se puede seguir.
async fn certificate(
    tls: &TlsStream<NetStream>,
    setup: &TlsSetup,
    session: &Session,
    plan: &Plan,
    prompter: &Prompter,
    rec: &Recorder,
) -> Option<Vec<u8>> {
    let open = rec.begin(tr("Certificado TLS"));
    let Some(der) = leaf(tls) else {
        rec.end(
            open,
            failed(tr("El servidor no presentó ningún certificado TLS")),
        );
        return None;
    };
    let fingerprint = trust::fingerprint(&der);
    let mut done = Done::new(Status::Ok).line(trf!(
        "Huella del certificado: {fingerprint}",
        fingerprint = fingerprint.clone()
    ));
    let reason = match setup.take_verdict() {
        Some(Ok(())) => {
            rec.end(
                open,
                done.line(tr("Lo firma una autoridad conocida para este nombre")),
            );
            return Some(der);
        }
        Some(Err(e)) => crate::ftp::certificate_problem(&e),
        None => tr("No se ha podido comprobar.").to_string(),
    };
    done = done.line(reason.clone());
    let host = session.host.trim();
    let port = session.port;
    let file = crate::paths::tls_known_hosts_file();
    match trust::check(&file, host, port, &fingerprint) {
        Ok(TrustStatus::Trusted) => {
            rec.end(open, done.line(tr("Coincide con el guardado")));
            Some(der)
        }
        Ok(TrustStatus::Unknown) if !plan.test_auth => {
            done.status = Status::Warn;
            rec.end(
                open,
                done.line(tr(
                    "Nuevo: no hay ninguno guardado para este equipo; al conectar se te \
                     preguntará si confías en él",
                ))
                .hint(
                    tr("Es la primera vez que este equipo se conecta a ese servidor FTP."),
                    tr(
                        "Compara la huella con la que te dé el administrador del servidor antes de \
                         aceptarlo.",
                    ),
                ),
            );
            Some(der)
        }
        Ok(TrustStatus::Unknown) => {
            // Como al conectar: se pregunta y, si se acepta, se guarda. Lo que
            // tarde el usuario en contestar no cuenta.
            let elapsed = open.started.elapsed();
            // («certificado TLS» es la marca, sin traducir, por la que la
            // interfaz distingue la pregunta; tras el salto va el motivo.)
            let accepted = tokio::time::timeout(
                ASK_TIMEOUT,
                prompter.confirm_host_key(
                    host,
                    port,
                    format!("certificado TLS\n{reason}"),
                    fingerprint.clone(),
                ),
            )
            .await
            .unwrap_or(false);
            if !accepted {
                done.status = Status::Fail;
                rec.finish(
                    open,
                    done.line(tr("Has rechazado el certificado nuevo")).hint(
                        tr("Has rechazado el certificado nuevo del servidor."),
                        tr(
                            "Si no lo esperabas, pregunta al administrador del servidor por su \
                             huella antes de aceptarlo.",
                        ),
                    ),
                    Some(elapsed),
                );
                return None;
            }
            if let Err(e) = trust::remember(&file, host, port, &fingerprint) {
                done.status = Status::Fail;
                rec.finish(open, done.line(v(format!("{e:#}"))), Some(elapsed));
                return None;
            }
            rec.finish(
                open,
                done.line(tr("Nuevo: lo has aceptado y se ha guardado")),
                Some(elapsed),
            );
            Some(der)
        }
        Ok(TrustStatus::Changed { expected }) => {
            done.status = Status::Fail;
            rec.end(
                open,
                done.line(trf!(
                    "¡EL CERTIFICADO TLS DE {host}:{port} HA CAMBIADO! Puede ser un intento de \
                     suplantación (ataque de intermediario) o que el servidor haya renovado su \
                     certificado. Huella recibida: {fingerprint}. Huella recordada: {expected}. \
                     Si el cambio es legítimo, elimina la entrada «{entry}:{port}» de {file} y \
                     vuelve a conectar.",
                    host = v(host),
                    port,
                    fingerprint,
                    expected,
                    entry = v(host.to_lowercase()),
                    file = v(file.display())
                ))
                .hint(
                    tr(
                        "El certificado del servidor no es el que se guardó: o se ha renovado, o \
                         alguien se hace pasar por el servidor.",
                    ),
                    tr(
                        "Pregunta al administrador si el certificado ha cambiado antes de volver a \
                         conectar.",
                    ),
                ),
            );
            None
        }
        Err(e) => {
            done.status = Status::Fail;
            rec.end(open, done.line(v(format!("{e:#}"))));
            None
        }
    }
}

/// `PBSZ 0` y `PROT P`: los canales de datos, también cifrados (sin ellos
/// GodRemote no conecta). `false` si no se puede seguir.
async fn protect_data(control: &mut Control, rec: &Recorder) -> bool {
    let open = rec.begin(tr("Cifrado de los canales de datos"));
    for command in ["PBSZ 0", "PROT P"] {
        match control.cmd(command).await {
            Ok(reply) if reply.is_ok() => {}
            Ok(reply) => {
                rec.end(
                    open,
                    failed(trf!(
                        "El servidor no deja cifrar los canales de datos ({command}): {reply}",
                        command,
                        reply = v(reply.quote())
                    ))
                    .hint(
                        tr(
                            "Sin cifrar los canales de datos, los ficheros y los listados \
                             viajarían en claro: GodRemote no conecta así.",
                        ),
                        tr("Revisa la configuración TLS del servidor."),
                    ),
                );
                return false;
            }
            Err(e) => {
                rec.end(open, failed(v(format!("{e:#}"))));
                return false;
            }
        }
    }
    rec.end(
        open,
        Done::new(Status::Ok).line(tr(
            "El servidor acepta cifrar también los canales de datos (PROT P)",
        )),
    );
    true
}

/// `FEAT`: lo que el servidor dice que sabe hacer. `Some(None)` si hay que
/// volver a preguntar tras entrar (hay servidores que no contestan antes);
/// `None` si se ha perdido la conexión.
async fn features(control: &mut Control, logged_in: bool, rec: &Recorder) -> Option<Option<Feats>> {
    let title = tr("Funciones del servidor (FEAT)");
    let open = rec.begin(title);
    let reply = match control.cmd("FEAT").await {
        Ok(reply) => reply,
        Err(e) => {
            rec.end(open, failed(v(format!("{e:#}"))));
            return None;
        }
    };
    if reply.code == 211 {
        let feats = Feats::parse(&reply);
        rec.end(open, features_done(&feats));
        return Some(Some(feats));
    }
    if reply.code == 530 && !logged_in {
        rec.end(
            open,
            Done::new(Status::Info).line(tr(
                "El servidor solo contesta a FEAT tras entrar: se pregunta después, si se prueba \
                 la autenticación",
            )),
        );
        return Some(None);
    }
    rec.end(
        open,
        Done::new(Status::Info).line(trf!(
            "El servidor no contesta a FEAT ({reply}): se usarán las órdenes básicas",
            reply = v(reply.quote())
        )),
    );
    Some(Some(Feats::default()))
}

/// Lo que anuncia el servidor, y lo que falta y qué supone.
fn features_done(feats: &Feats) -> Done {
    let known = [
        (feats.epsv, "EPSV"),
        (feats.mlsd, "MLSD"),
        (feats.mfmt, "MFMT"),
        (feats.mdtm, "MDTM"),
        (feats.size, "SIZE"),
        (feats.rest_stream, "REST STREAM"),
        (feats.utf8, "UTF8"),
    ];
    let offered: Vec<&str> = known
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, name)| *name)
        .collect();
    let mut done = Done::new(Status::Info).line(if offered.is_empty() {
        tr("No anuncia ninguna de las que usa GodRemote").to_string()
    } else {
        trf!("Anuncia: {list}", list = offered.join(", "))
    });
    if !feats.epsv {
        done = done.line(tr("Sin EPSV: los canales de datos se piden con PASV"));
    }
    if !feats.mlsd {
        done = done.line(tr(
            "Sin MLSD: el listado es el de LIST, con fechas aproximadas",
        ));
    }
    if !feats.mfmt && !feats.mdtm {
        done = done.line(tr(
            "Sin MFMT ni MDTM: al sincronizar no se pueden comparar ni fijar las fechas",
        ));
    } else if !feats.mfmt {
        done = done.line(tr(
            "Sin MFMT: al sincronizar, la fecha se fija con MDTM si el servidor lo permite",
        ));
    }
    if !feats.rest_stream {
        done = done.line(tr(
            "Sin REST STREAM: una transferencia cortada no se puede reanudar",
        ));
    }
    if !feats.utf8 {
        done = done.line(tr("Sin UTF8: los nombres con acentos pueden verse mal"));
    }
    done
}

/// `USER` y `PASS` (o la entrada anónima), con un solo intento. `false` si
/// no se ha entrado.
async fn authenticate(
    control: &mut Control,
    session: &Session,
    anonymous: bool,
    password: Option<Zeroizing<String>>,
    problem: Option<String>,
    prompter: &Prompter,
    rec: &Recorder,
) -> bool {
    let open = rec.begin(tr("Autenticación"));
    // (El aviso ya dice si es de KeePass o de Bitwarden.)
    if let Some(problem) = problem {
        rec.progress(open, v(problem));
    }
    if !anonymous && crate::keepass::needs_user(session) {
        rec.end(
            open,
            failed(tr(
                "Falta el usuario: no lo indican ni el equipo ni la entrada",
            )),
        );
        return false;
    }
    let host = session.host.trim();
    let user = if anonymous {
        "anonymous".to_string()
    } else {
        session.username.trim().to_string()
    };
    let wrong = (
        tr("El servidor no ha aceptado el usuario o la contraseña."),
        tr(
            "Comprueba el usuario y la contraseña; si la guardada ya no vale, bórrala en el visor \
             del baúl para que se pregunte. Varios intentos fallidos seguidos pueden bloquear la \
             cuenta.",
        ),
    );
    let refused_anonymous = (
        tr("El servidor no admite la entrada anónima."),
        tr(
            "Quita «Anónimo» e indica un usuario, o pide al administrador que la active en el \
             servidor.",
        ),
    );
    let command = match crate::ftp::with_arg("USER", &user) {
        Ok(command) => command,
        Err(e) => {
            rec.end(open, failed(v(format!("{e:#}"))));
            return false;
        }
    };
    let reply = match control.cmd(&command).await {
        Ok(reply) => reply,
        Err(e) => {
            rec.end(open, failed(v(format!("{e:#}"))));
            return false;
        }
    };
    let accepted = |anonymous: bool| {
        Done::new(Status::Ok).line(if anonymous {
            tr("Aceptada la entrada anónima").to_string()
        } else {
            trf!("Aceptada: contraseña, como «{user}»", user = v(&user))
        })
    };
    match reply.code {
        // (Hay servidores que dejan entrar como `anonymous` sin pedir nada.)
        230 if anonymous => {
            rec.end(open, accepted(true));
            return true;
        }
        230 => {
            rec.end(
                open,
                Done::new(Status::Ok).line(trf!(
                    "El servidor deja entrar como «{user}» sin contraseña",
                    user = v(&user)
                )),
            );
            return true;
        }
        331 | 332 => {}
        _ => {
            let (meaning, advice) = if anonymous {
                refused_anonymous
            } else {
                (
                    tr("El servidor no acepta ese usuario (o exige cifrar antes de entrar)."),
                    tr(
                        "Comprueba el usuario. Si el equipo está «Sin cifrar», prueba «FTPS \
                         explícito (AUTH TLS)».",
                    ),
                )
            };
            rec.end(
                open,
                failed(trf!(
                    "El servidor no acepta el usuario: {reply}",
                    reply = v(reply.quote())
                ))
                .hint(meaning, advice),
            );
            return false;
        }
    }
    // La contraseña: la anónima, la del baúl (o de la entrada) o se
    // pregunta.
    let mut save = false;
    let password = match (anonymous, password) {
        (true, _) => Zeroizing::new(crate::ftp::ANONYMOUS_PASSWORD.to_string()),
        (false, Some(password)) => password,
        (false, None) => {
            let message = trf!("Contraseña FTP de {user}@{host}", user, host);
            let can_save = session.can_save_secrets();
            let question = prompter.secret("FTP", &message, false, can_save);
            let asked = tokio::time::timeout(ASK_TIMEOUT, question)
                .await
                .ok()
                .flatten();
            let Some(answer) = asked else {
                rec.end(
                    open,
                    Done::new(Status::Skipped).line(tr("Autenticación cancelada")),
                );
                return false;
            };
            save = answer.save && can_save;
            Zeroizing::new(answer.value)
        }
    };
    if password.contains(['\r', '\n', '\0']) {
        rec.end(
            open,
            failed(tr("La contraseña no puede llevar saltos de línea")),
        );
        return false;
    }
    // Un solo intento: cada rechazo cuenta como un fallo en el servidor.
    let sent = control.send(&format!("PASS {}", password.as_str())).await;
    let reply = match sent {
        Ok(()) => control.read().await,
        Err(e) => Err(e),
    };
    let reply = match reply {
        Ok(reply) => reply,
        Err(e) => {
            rec.end(open, failed(v(format!("{e:#}"))));
            return false;
        }
    };
    match reply.code {
        230 | 202 => {
            if save {
                rec.save(vec![(session.password_key(), password.to_string())]);
            }
            let mut done = accepted(anonymous);
            if session.ftp.security == FtpSecurity::Plain && !anonymous {
                done.status = Status::Warn;
                done = done.line(tr(
                    "La contraseña ha viajado sin cifrar (lo aceptaste para este equipo)",
                ));
            }
            rec.end(open, done);
            true
        }
        332 => {
            rec.end(
                open,
                failed(tr(
                    "El servidor pide una cuenta (ACCT), y GodRemote no la admite",
                )),
            );
            false
        }
        _ => {
            let (meaning, advice) = if anonymous { refused_anonymous } else { wrong };
            rec.end(
                open,
                failed(trf!(
                    "El servidor no ha aceptado la contraseña: {reply}",
                    reply = v(reply.quote())
                ))
                .hint(meaning, advice),
            );
            false
        }
    }
}

/// `PWD`: la carpeta en la que se entra. Su ruta va como texto del servidor
/// (puede llevar nombres de clientes, de proyectos…): no va al informe
/// cuando se ocultan nombres.
async fn home(control: &mut Control, rec: &Recorder) {
    let open = rec.begin(tr("Carpeta inicial"));
    let done = match control.cmd("PWD").await {
        Ok(reply) if reply.code == 257 => match crate::ftp::parse_pwd(reply.first()) {
            Some(path) => Done::new(Status::Ok)
                .line(tr("El servidor dice en qué carpeta se entra (PWD)"))
                .server([printable(path.as_bytes(), 300)]),
            None => Done::new(Status::Warn).line(tr("Respuesta de PWD no válida")),
        },
        Ok(reply) => Done::new(Status::Warn).line(trf!(
            "El servidor no dice en qué carpeta se entra: {reply}",
            reply = v(reply.quote())
        )),
        Err(e) => failed(v(format!("{e:#}"))),
    };
    rec.end(open, done);
}

/// Lo que hace falta para abrir un canal de datos como al conectar.
struct Data<'a> {
    session: &'a Session,
    way: &'a Way,
    hop: Option<&'a Handle>,
    /// Dirección del servidor, si la conexión es directa.
    peer: Option<IpAddr>,
    tls: Option<&'a TlsSetup>,
    /// El certificado del canal de control: el de datos debe traer el mismo.
    cert: Option<&'a [u8]>,
}

/// Las líneas que ya llevaba el paso, delante de las de cómo acaba.
fn after(lines: Vec<String>, mut done: Done) -> Done {
    let mut all = lines;
    all.append(&mut done.lines);
    done.lines = all;
    done
}

impl Data<'_> {
    /// Un canal de datos en modo pasivo (`EPSV`, o `PASV`) y `LIST` de la
    /// carpeta inicial. Los nombres van como texto del servidor (no se
    /// enseñan al ocultar nombres).
    async fn list(&self, control: &mut Control, feats: Feats, rec: &Recorder) {
        let open = rec.begin(tr("Canal de datos (modo pasivo)"));
        let mut lines = vec![];
        let done = match self.try_list(control, feats, &mut lines).await {
            Ok(done) | Err(done) => done,
        };
        rec.end(open, after(lines, done));
    }

    /// Lo de [`Data::list`]: lo que se va viendo va a `lines`; lo que
    /// devuelve es cómo acaba.
    async fn try_list(
        &self,
        control: &mut Control,
        feats: Feats,
        lines: &mut Vec<String>,
    ) -> Result<Done, Done> {
        let port = self.passive(control, lines).await?;
        let tcp = self
            .way
            .open_port(self.session, port, self.hop)
            .await
            .map_err(|e| {
                failed(trf!(
                    "No se ha podido abrir el canal de datos (puerto {port}): {error}",
                    port,
                    error = v(format!("{e:#}"))
                ))
                .hint(
                    tr(
                        "El servidor da un puerto para los datos, pero no se puede conectar con \
                         él: un cortafuegos no deja pasar los puertos pasivos, o el servidor está \
                         detrás de un NAT mal configurado.",
                    ),
                    tr(
                        "En el servidor, abre en el cortafuegos el rango de puertos pasivos (en \
                         vsftpd, pasv_min_port y pasv_max_port).",
                    ),
                )
            })?;
        control
            .send("LIST")
            .await
            .map_err(|e| failed(v(format!("{e:#}"))))?;
        let (stream, resumed) = self.open_stream(control, tcp).await?;
        let Some(mut stream) = stream else {
            // Terminado sin nada que enviar.
            return Ok(Done::new(Status::Ok).line(tr("La carpeta inicial está vacía")));
        };
        if self.tls.is_some() {
            lines.push(if resumed {
                tr("Cifrado, reanudando la sesión TLS del canal de control").to_string()
            } else {
                tr("Cifrado").to_string()
            });
        }
        // El listado, acotado. Hay servidores que cierran el canal sin el
        // aviso TLS: como un final normal.
        let mut data = vec![];
        let read = tokio::time::timeout(LIST_TIMEOUT, async {
            let mut limited = (&mut stream).take(LIST_LIMIT as u64 + 1);
            limited.read_to_end(&mut data).await
        })
        .await;
        match read {
            Ok(Ok(_)) => {}
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {}
            Ok(Err(e)) => return Err(failed(v(e))),
            Err(_) => {
                return Err(failed(trf!(
                    "El listado no ha terminado en {secs} s",
                    secs = LIST_TIMEOUT.as_secs()
                )));
            }
        }
        drop(stream);
        let truncated = data.len() > LIST_LIMIT;
        data.truncate(LIST_LIMIT);
        match control.read().await {
            Ok(reply) if reply.is_ok() => {}
            // (Se ha dejado de leer a propósito: puede protestar.)
            Ok(_) if truncated => {}
            Ok(reply) => {
                return Err(failed(trf!(
                    "El servidor no da el listado por terminado: {reply}",
                    reply = v(reply.quote())
                )));
            }
            Err(e) => return Err(failed(v(format!("{e:#}")))),
        }
        let now = chrono::Utc::now().timestamp();
        let entries = parse_listing(&data, false, now);
        if entries.is_empty() && !data.iter().all(u8::is_ascii_whitespace) {
            return Ok(Done::new(Status::Warn)
                .line(tr(
                    "El listado no tiene un formato que GodRemote entienda: no se verá ningún \
                     fichero",
                ))
                .hint(
                    tr(
                        "El servidor escribe el listado de LIST de una forma que GodRemote no \
                         reconoce, y no ofrece MLSD.",
                    ),
                    tr(
                        "Comprueba el listado con otro cliente FTP; si el servidor puede ofrecer \
                         MLSD, actívalo.",
                    ),
                ));
        }
        let names: Vec<String> = entries
            .iter()
            .take(SHOWN_NAMES)
            .map(|entry| {
                let name = printable(entry.name.as_bytes(), 120);
                if entry.meta.kind == EntryKind::Dir {
                    format!("{name}/")
                } else {
                    name
                }
            })
            .collect();
        let mut done = Done::new(Status::Ok).line(match entries.len() {
            0 => tr("La carpeta inicial está vacía").to_string(),
            1 => tr("Listado de la carpeta inicial: 1 entrada").to_string(),
            n => trf!("Listado de la carpeta inicial: {n} entradas", n),
        });
        if truncated {
            done = done.line(trf!(
                "Solo se han leído los primeros {mib} MiB del listado",
                mib = LIST_LIMIT / (1024 * 1024)
            ));
        }
        if feats.mlsd {
            done = done.line(tr(
                "Al conectar se usa MLSD, que el servidor anuncia, en lugar de LIST",
            ));
        }
        Ok(done.server(names))
    }

    /// `EPSV` y, si no vale, `PASV`: el puerto del canal de datos (la
    /// dirección que anuncie `PASV` no se usa nunca).
    async fn passive(&self, control: &mut Control, lines: &mut Vec<String>) -> Result<u16, Done> {
        // A quién se abre (aquí solo sirve para saber si `PASV` anuncia otra
        // dirección: el canal va siempre por el mismo camino que el control).
        let data_host = match self.peer {
            Some(ip) => ip.to_string(),
            None => self.session.host.trim().to_string(),
        };
        let lost = |e: anyhow::Error| failed(v(format!("{e:#}")));
        let reply = control.cmd("EPSV").await.map_err(lost)?;
        if reply.code == 229
            && let Some(target) =
                passive::target(true, &reply.lines.join(" "), &data_host, self.peer)
        {
            lines.push(trf!("EPSV: puerto {port}", port = target.port));
            return Ok(target.port);
        }
        let no_port = |reply: &Reply| {
            failed(trf!(
                "El servidor no da un puerto de datos: {reply}",
                reply = v(reply.quote())
            ))
            .hint(
                tr("El servidor no deja abrir canales de datos en modo pasivo."),
                tr("GodRemote solo usa el modo pasivo: actívalo en el servidor."),
            )
        };
        if !(reply.is_ok() || reply.code / 100 == 5) {
            return Err(no_port(&reply));
        }
        lines.push(trf!(
            "EPSV no vale ({reply}): se prueba PASV",
            reply = v(reply.quote())
        ));
        let reply = control.cmd("PASV").await.map_err(lost)?;
        let target = (reply.code == 227)
            .then(|| passive::target(false, &reply.lines.join(" "), &data_host, self.peer))
            .flatten();
        let Some(target) = target else {
            return Err(no_port(&reply));
        };
        lines.push(trf!("PASV: puerto {port}", port = target.port));
        // Solo se sabe si la conexión es directa (si no, se ve el nombre).
        if self.peer.is_some()
            && let Some(ignored) = target.ignored
        {
            lines.push(trf!(
                "PASV anuncia otra dirección ({address}): no se usa; el canal se abre con el \
                 mismo servidor, como al conectar",
                address = v(ignored)
            ));
        }
        Ok(target.port)
    }

    /// La respuesta preliminar a `LIST` y, con TLS, la negociación del canal
    /// a la vez (unos servidores contestan antes de negociar y otros
    /// después). Devuelve el canal (`None` si no hay nada que enviar) y si
    /// ha reanudado la sesión TLS del de control.
    async fn open_stream(
        &self,
        control: &mut Control,
        tcp: NetStream,
    ) -> Result<(Option<Stream>, bool), Done> {
        let lost = |e: anyhow::Error| failed(v(format!("{e:#}")));
        let refused = |pre: &Reply| {
            let done = failed(trf!(
                "El servidor no envía el listado: {reply}",
                reply = v(pre.quote())
            ));
            if pre.code == 522 {
                done.hint(
                    tr(
                        "El servidor exige que el canal de datos reanude la sesión TLS del de \
                         control y no lo ha aceptado.",
                    ),
                    tr(
                        "En vsftpd, prueba con «require_ssl_reuse=NO»; en otros servidores, con \
                         su opción equivalente.",
                    ),
                )
            } else {
                done
            }
        };
        let Some(setup) = self.tls else {
            let pre = control.read().await.map_err(lost)?;
            return if pre.is_preliminary() {
                Ok((Some(Stream::Plain(Box::new(tcp))), false))
            } else if pre.is_ok() {
                Ok((None, false))
            } else {
                Err(refused(&pre))
            };
        };
        let handshake = tokio::time::timeout(TLS_TIMEOUT, setup.connect(tcp));
        tokio::pin!(handshake);
        let (pre, early) = {
            let reading = control.read();
            tokio::pin!(reading);
            tokio::select! {
                pre = &mut reading => (pre, None),
                tls = &mut handshake => (reading.await, Some(tls)),
            }
        };
        let pre = pre.map_err(lost)?;
        if !pre.is_preliminary() {
            return if pre.is_ok() {
                Ok((None, false))
            } else {
                Err(refused(&pre))
            };
        }
        let secured = match early {
            Some(tls) => tls,
            None => handshake.await,
        };
        let secured = match secured {
            Ok(Ok(secured)) => secured,
            Ok(Err(e)) => {
                return Err(lost(e).hint(
                    tr("No se ha podido cifrar el canal de datos."),
                    tr("Revisa la configuración TLS del servidor."),
                ));
            }
            Err(_) => {
                return Err(failed(trf!(
                    "El servidor no ha contestado en {secs} s",
                    secs = TLS_TIMEOUT.as_secs()
                )));
            }
        };
        // Un canal de datos con otro certificado no es del mismo servidor.
        if let (Some(theirs), Some(ours)) = (leaf(&secured), self.cert)
            && theirs != ours
        {
            return Err(failed(tr(
                "El canal de datos presenta otro certificado que el de control: se corta",
            )));
        }
        let resumed = secured.get_ref().1.handshake_kind() == Some(HandshakeKind::Resumed);
        Ok((Some(Stream::Tls(Box::new(secured))), resumed))
    }
}
