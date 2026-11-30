//! Lo propio de cada protocolo que no es SSH: los primeros bytes de Telnet,
//! la versión y los tipos de seguridad de VNC, la negociación X.224 de RDP
//! (y su certificado TLS) y el puerto serie.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::network::{Handle, Reached, printable};
use super::{Done, Plan, Recorder, Status, v};
use crate::i18n::tr;
use crate::model::Session;
use crate::ssh::NetStream;
use crate::{mark, trf};

/// Lo que se espera a que el servidor diga algo.
const GREETING_TIMEOUT: Duration = Duration::from_secs(10);
/// Telnet: lo que se espera al primer byte (hay servicios que no dicen nada
/// hasta que se escribe algo).
const TELNET_WAIT: Duration = Duration::from_secs(5);
const NEGOTIATION_TIMEOUT: Duration = Duration::from_secs(15);

/// Telnet: lo primero que envía el servidor.
pub(super) async fn telnet(mut stream: NetStream, rec: &Recorder) {
    let open = rec.begin(tr("Primeros bytes"));
    let mut received = vec![];
    let mut buf = [0u8; 1024];
    match tokio::time::timeout(TELNET_WAIT, stream.read(&mut buf)).await {
        Err(_) => {
            rec.end(
                open,
                Done::new(Status::Warn)
                    .line(trf!(
                        "El servidor no ha enviado nada en {secs} s",
                        secs = TELNET_WAIT.as_secs()
                    ))
                    .hint(
                        tr(
                            "La conexión está abierta, pero el servidor calla: hay servicios que \
                             no dicen nada hasta que se escribe algo, y otros que no son Telnet.",
                        ),
                        tr("Conecta y pulsa Intro; si no contesta, comprueba el puerto."),
                    ),
            );
            return;
        }
        Ok(Err(e)) => {
            rec.end(open, Done::new(Status::Fail).line(v(e)));
            return;
        }
        Ok(Ok(0)) => {
            rec.end(
                open,
                Done::new(Status::Fail)
                    .line(tr("El servidor ha cerrado la conexión nada más abrirla"))
                    .hint(
                        tr(
                            "El servidor no acepta conexiones de este equipo (TCP Wrappers, un \
                             límite de conexiones…) o el servicio está fallando.",
                        ),
                        tr("Mira el registro del servidor."),
                    ),
            );
            return;
        }
        Ok(Ok(n)) => received.extend_from_slice(&buf[..n]),
    }
    // Lo que llegue enseguida detrás.
    while received.len() < 4096 {
        match tokio::time::timeout(Duration::from_millis(400), stream.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => received.extend_from_slice(&buf[..n]),
            _ => break,
        }
    }
    let mut codec = crate::telnet::TelnetCodec::new(80, 24);
    let (mut data, mut reply) = (vec![], vec![]);
    codec.receive(&received, &mut data, &mut reply);
    let text: Vec<String> = String::from_utf8_lossy(&data)
        .lines()
        .map(|line| printable(line.as_bytes(), 120))
        .filter(|line| !line.is_empty())
        .take(6)
        .collect();
    let done = Done::new(Status::Ok)
        .line(trf!("Recibidos {n} bytes", n = received.len()))
        .line(if received.contains(&255) {
            tr("El servidor negocia opciones de Telnet")
        } else {
            tr("Sin negociación de Telnet: puede que no sea un servidor Telnet")
        })
        .server(text);
    rec.end(open, done);
    let _ = stream.shutdown().await;
}

/// Nombres de los tipos de seguridad de VNC más conocidos.
fn vnc_security_name(kind: u8) -> String {
    let name = match kind {
        1 => mark!("ninguna"),
        2 => mark!("autenticación VNC (contraseña)"),
        5 => "RA2",
        6 => "RA2ne",
        16 => "Tight",
        17 => "Ultra",
        18 => "TLS",
        19 => "VeNCrypt",
        20 => "SASL",
        21 => "MD5",
        30 => "Apple (ARD)",
        113 => "MS-Logon II",
        other => return trf!("tipo {n}", n = other),
    };
    format!("{} ({kind})", tr(name))
}

async fn read_reason<R: AsyncRead + Unpin>(rd: &mut R) -> String {
    let Ok(len) = rd.read_u32().await else {
        return String::new();
    };
    let mut buf = vec![0u8; (len as usize).min(1024)];
    if rd.read_exact(&mut buf).await.is_err() {
        return String::new();
    }
    printable(&buf, 300)
}

/// VNC: la versión del protocolo RFB y los tipos de seguridad que ofrece.
pub(super) async fn vnc(mut stream: NetStream, rec: &Recorder) {
    let open = rec.begin(tr("Protocolo RFB (VNC)"));
    let done = match tokio::time::timeout(NEGOTIATION_TIMEOUT, rfb(&mut stream)).await {
        Ok(Ok(done)) => done,
        Ok(Err(e)) => Done::new(Status::Fail).line(v(format!("{e:#}"))).hint(
            tr("En ese puerto no hay un servidor VNC, o no ha seguido el protocolo."),
            tr("Comprueba el puerto (el de VNC suele ser el 5900 más el número de pantalla)."),
        ),
        Err(_) => Done::new(Status::Fail)
            .line(trf!(
                "El servidor no ha contestado en {secs} s",
                secs = NEGOTIATION_TIMEOUT.as_secs()
            ))
            .hint(
                tr("En ese puerto no hay un servidor VNC, o no ha seguido el protocolo."),
                tr("Comprueba el puerto (el de VNC suele ser el 5900 más el número de pantalla)."),
            ),
    };
    rec.end(open, done);
    let _ = stream.shutdown().await;
}

/// La negociación RFB hasta la lista de tipos de seguridad (sin elegir
/// ninguno: no se envía ninguna contraseña).
pub(super) async fn rfb<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S) -> Result<Done> {
    let mut banner = [0u8; 12];
    match tokio::time::timeout(GREETING_TIMEOUT, stream.read_exact(&mut banner)).await {
        Err(_) => bail!(
            "{}",
            trf!(
                "El servidor no ha enviado nada en {secs} s",
                secs = GREETING_TIMEOUT.as_secs()
            )
        ),
        Ok(Err(_)) => bail!(
            "{}",
            tr("El servidor ha cerrado la conexión sin presentarse")
        ),
        Ok(Ok(_)) => {}
    }
    if &banner[..4] != b"RFB " || banner[11] != b'\n' {
        return Ok(Done::new(Status::Fail)
            .line(tr("Lo que contesta no es un servidor VNC"))
            .server([printable(&banner, 12)])
            .hint(
                tr("En ese puerto hay otro servicio, no un servidor VNC."),
                tr("Comprueba el puerto (el de VNC suele ser el 5900 más el número de pantalla)."),
            ));
    }
    let number = |bytes: &[u8]| -> Option<u32> { std::str::from_utf8(bytes).ok()?.parse().ok() };
    let (Some(major), Some(minor)) = (number(&banner[4..7]), number(&banner[8..11])) else {
        bail!("{}", tr("Versión RFB no válida"));
    };
    // La misma versión que pediría el cliente integrado.
    let ours = match (major, minor) {
        (3, 0..=6) => 3,
        (3, 7) => 7,
        _ => 8,
    };
    stream
        .write_all(format!("RFB 003.00{ours}\n").as_bytes())
        .await?;
    let mut done = Done::new(Status::Ok)
        .line(trf!(
            "Versión del servidor: RFB {major}.{minor}",
            major,
            minor
        ))
        .line(trf!("Versión acordada: RFB 3.{ours}", ours));
    let types = if ours == 3 {
        match stream.read_u32().await? {
            0 => {
                let reason = read_reason(stream).await;
                return Ok(done
                    .line(trf!(
                        "El servidor ha rechazado la conexión: {reason}",
                        reason = v(reason)
                    ))
                    .hint(
                        tr("El servidor VNC no acepta conexiones ahora (demasiados intentos fallidos, otro cliente conectado…)."),
                        tr("Espera un poco o revisa la configuración del servidor."),
                    )
                    .failed());
            }
            kind => vec![kind.min(255) as u8],
        }
    } else {
        let count = stream.read_u8().await?;
        if count == 0 {
            let reason = read_reason(stream).await;
            return Ok(done
                .line(trf!(
                    "El servidor ha rechazado la conexión: {reason}",
                    reason = v(reason)
                ))
                .hint(
                    tr("El servidor VNC no acepta conexiones ahora (demasiados intentos fallidos, otro cliente conectado…)."),
                    tr("Espera un poco o revisa la configuración del servidor."),
                )
                .failed());
        }
        let mut types = vec![0u8; count as usize];
        stream.read_exact(&mut types).await?;
        types
    };
    let names: Vec<String> = types.iter().map(|t| vnc_security_name(*t)).collect();
    done = done.line(trf!(
        "Tipos de seguridad que ofrece: {types}",
        types = names.join(", ")
    ));
    done = if types.contains(&1) {
        done.line(tr("Se usaría: ninguna (sin contraseña)"))
    } else if types.contains(&2) {
        done.line(tr("Se usaría: autenticación VNC (contraseña)"))
    } else {
        done.line(tr("Ninguno de los que admite GodRemote"))
            .hint(
                tr(
                    "GodRemote solo admite «ninguna» y «autenticación VNC» (contraseña): con este \
                     servidor no podrá entrar.",
                ),
                tr(
                    "Configura en el servidor una contraseña VNC clásica, o usa un túnel SSH hasta \
                     un servidor VNC que la tenga.",
                ),
            )
            .warned()
    };
    Ok(done)
}

impl Done {
    fn failed(mut self) -> Self {
        self.status = Status::Fail;
        self
    }

    fn warned(mut self) -> Self {
        self.status = Status::Warn;
        self
    }
}

/// Protocolos de seguridad de RDP (`requestedProtocols`).
const RDP_STANDARD: u32 = 0;
const RDP_TLS: u32 = 1;
const RDP_NLA: u32 = 2;
const RDP_NLA_EX: u32 = 8;

/// Lo que contesta un servidor RDP a la negociación X.224.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Nego {
    /// Elige este protocolo.
    Selected(u32),
    /// Rechaza lo pedido, con este código.
    Failure(u32),
    /// No negocia (servidores muy antiguos): seguridad RDP estándar.
    Plain,
}

impl Nego {
    fn uses_tls(self) -> bool {
        matches!(self, Nego::Selected(p) if p & (RDP_TLS | RDP_NLA | RDP_NLA_EX) != 0)
    }

    fn uses_nla(self) -> bool {
        matches!(self, Nego::Selected(p) if p & (RDP_NLA | RDP_NLA_EX) != 0)
    }
}

fn rdp_protocol_name(protocol: u32) -> String {
    match protocol {
        RDP_STANDARD => tr("seguridad RDP estándar (sin TLS)").into(),
        RDP_TLS => "TLS".into(),
        RDP_NLA => tr("TLS con NLA (CredSSP)").into(),
        RDP_NLA_EX => tr("TLS con NLA (CredSSP ampliado)").into(),
        4 => "RDSTLS".into(),
        0x10 => "Azure AD (RDSAAD)".into(),
        other => trf!("protocolo {n}", n = other),
    }
}

fn rdp_failure_text(code: u32) -> String {
    match code {
        1 => tr("el servidor exige TLS").into(),
        2 => tr("el servidor no admite TLS: solo la seguridad RDP estándar").into(),
        3 => tr("el servidor no tiene un certificado válido").into(),
        4 => tr("el servidor dice que la petición no es coherente").into(),
        5 => tr("el servidor exige NLA (autenticación de red)").into(),
        6 => tr("el servidor exige TLS con certificado de cliente").into(),
        other => trf!(
            "el servidor rechaza la negociación (código {code})",
            code = other
        ),
    }
}

/// Envía una petición de conexión X.224 pidiendo `requested` y lee lo que
/// el servidor elige.
pub(super) async fn x224<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    requested: u32,
) -> Result<Nego> {
    // TPKT (4) + X.224 Connection Request (7) + RDP_NEG_REQ (8).
    let mut request = vec![
        0x03, 0x00, 0x00, 0x13, 0x0E, 0xE0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x08, 0x00,
    ];
    request.extend_from_slice(&requested.to_le_bytes());
    stream.write_all(&request).await?;
    stream.flush().await?;
    let mut head = [0u8; 4];
    stream.read_exact(&mut head).await.map_err(|_| {
        anyhow!(
            "{}",
            tr("El servidor ha cerrado la conexión sin contestar a la negociación")
        )
    })?;
    let length = u16::from_be_bytes([head[2], head[3]]) as usize;
    if head[0] != 3 || !(11..=1024).contains(&length) {
        bail!("{}", tr("Lo que contesta no es un servidor RDP"));
    }
    let mut body = vec![0u8; length - 4];
    stream.read_exact(&mut body).await?;
    // X.224 Connection Confirm: longitud, código 0xD0, referencias y clase.
    if body[1] & 0xF0 != 0xD0 {
        bail!("{}", tr("Lo que contesta no es un servidor RDP"));
    }
    let negotiation = &body[7..];
    if negotiation.len() < 8 {
        return Ok(Nego::Plain);
    }
    let value = u32::from_le_bytes([
        negotiation[4],
        negotiation[5],
        negotiation[6],
        negotiation[7],
    ]);
    Ok(match negotiation[0] {
        2 => Nego::Selected(value),
        3 => Nego::Failure(value),
        _ => Nego::Plain,
    })
}

/// RDP: qué seguridad negocia el servidor, si exige NLA, si admite la
/// estándar y, con el cliente integrado, su certificado TLS. Cada pregunta
/// es una conexión nueva con el mismo equipo y puerto.
pub(super) async fn rdp(
    reached: Reached,
    session: &Session,
    hop: Option<&Handle>,
    plan: &Plan,
    rec: &Recorder,
) {
    let open = rec.begin(tr("Negociación X.224"));
    let not_rdp = (
        tr("En ese puerto no hay un servidor RDP, o no ha seguido el protocolo."),
        tr(
            "Comprueba el puerto (el de RDP suele ser el 3389) y que el Escritorio remoto está activado.",
        ),
    );
    let mut first = reached.stream;
    let offer = RDP_TLS | RDP_NLA | RDP_NLA_EX;
    let chosen = match tokio::time::timeout(NEGOTIATION_TIMEOUT, x224(&mut first, offer)).await {
        Ok(Ok(nego)) => nego,
        Ok(Err(e)) => {
            rec.end(
                open,
                Done::new(Status::Fail)
                    .line(v(format!("{e:#}")))
                    .hint(not_rdp.0, not_rdp.1),
            );
            return;
        }
        Err(_) => {
            rec.end(
                open,
                Done::new(Status::Fail)
                    .line(trf!(
                        "El servidor no ha contestado en {secs} s",
                        secs = NEGOTIATION_TIMEOUT.as_secs()
                    ))
                    .hint(not_rdp.0, not_rdp.1),
            );
            return;
        }
    };
    let mut done = Done::new(Status::Ok);
    done = match chosen {
        Nego::Selected(protocol) => done.line(trf!(
            "Pidiendo TLS o NLA, el servidor elige: {protocol}",
            protocol = rdp_protocol_name(protocol)
        )),
        Nego::Failure(code) => done.line(trf!(
            "Pidiendo TLS o NLA: {why}",
            why = rdp_failure_text(code)
        )),
        Nego::Plain => done.line(tr(
            "El servidor no negocia: solo admite la seguridad RDP estándar (sin TLS)",
        )),
    };

    // El certificado, con esta misma conexión (el servidor espera ya el
    // saludo TLS).
    let host = session.host.trim().to_string();
    let port = session.port;
    let tls = if chosen.uses_tls() && plan.embedded_rdp {
        let started = Instant::now();
        let checked = tls_certificate(first, &host, port, reached.peer).await;
        Some((checked, started.elapsed()))
    } else {
        drop(first);
        None
    };

    // ¿Exige NLA? Se pide solo TLS.
    if chosen.uses_nla() {
        let answer = match reached.way.reopen(session, hop).await {
            Ok(mut stream) => {
                tokio::time::timeout(NEGOTIATION_TIMEOUT, x224(&mut stream, RDP_TLS)).await
            }
            Err(e) => Ok(Err(e)),
        };
        done = match answer {
            Ok(Ok(Nego::Failure(5))) => done.line(tr("Exige NLA: sí")),
            Ok(Ok(Nego::Selected(RDP_TLS))) => {
                done.line(tr("Exige NLA: no (también acepta TLS sin NLA)"))
            }
            Ok(Ok(Nego::Failure(code))) => done.line(trf!(
                "Pidiendo solo TLS: {why}",
                why = rdp_failure_text(code)
            )),
            Ok(Ok(other)) => done.line(trf!(
                "Pidiendo solo TLS, contesta: {answer}",
                answer = format!("{other:?}")
            )),
            Ok(Err(e)) => done.line(trf!(
                "No se ha podido preguntar si exige NLA: {error}",
                error = v(format!("{e:#}"))
            )),
            Err(_) => done.line(tr("No se ha podido preguntar si exige NLA: no contesta")),
        };
        if session.username.trim().is_empty()
            && session.keepass.is_none()
            && session.bitwarden.is_none()
        {
            done = done
                .line(tr(
                    "El servidor exige autenticación de red (NLA): indica el usuario en la sesión",
                ))
                .warned();
        }
    } else if matches!(chosen, Nego::Selected(RDP_TLS)) {
        done = done.line(tr("Admite NLA: no"));
    }

    // ¿Admite todavía la seguridad estándar, sin TLS?
    let standard = match reached.way.reopen(session, hop).await {
        Ok(mut stream) => {
            tokio::time::timeout(NEGOTIATION_TIMEOUT, x224(&mut stream, RDP_STANDARD)).await
        }
        Err(e) => Ok(Err(e)),
    };
    let only_standard = matches!(chosen, Nego::Plain | Nego::Failure(2));
    done = match standard {
        Ok(Ok(Nego::Selected(RDP_STANDARD) | Nego::Plain)) => {
            let done = done.line(tr(
                "Admite también la seguridad RDP estándar, sin TLS (débil)",
            ));
            if only_standard {
                done
            } else {
                done.hint(
                    tr(
                        "El servidor deja conectar sin TLS, con un cifrado antiguo y sin \
                         comprobar su identidad.",
                    ),
                    tr(
                        "En el servidor, exige TLS o NLA (en Windows: «Requerir el uso de una \
                         capa de seguridad específica» en las directivas de Escritorio remoto).",
                    ),
                )
                .warned()
            }
        }
        Ok(Ok(_)) => done.line(tr("No admite la seguridad RDP estándar (sin TLS)")),
        Ok(Err(e)) => done.line(trf!(
            "No se ha podido preguntar por la seguridad estándar: {error}",
            error = v(format!("{e:#}"))
        )),
        Err(_) => done.line(tr(
            "No se ha podido preguntar por la seguridad estándar: no contesta",
        )),
    };
    if only_standard {
        done = done.hint(
            tr("El servidor solo admite la seguridad RDP estándar, sin TLS: es antigua y débil."),
            tr("Activa TLS o NLA en el servidor; el cliente RDP integrado no se conecta sin ellos."),
        );
        done.status = if plan.embedded_rdp {
            Status::Fail
        } else {
            Status::Warn
        };
    }
    rec.end(open, done);

    match tls {
        Some((checked, elapsed)) => {
            let open = rec.begin(tr("Certificado TLS"));
            rec.finish(open, checked, Some(elapsed));
        }
        None if !chosen.uses_tls() => {}
        None if !crate::HAS_EMBEDDED_RDP => rec.note(
            tr("Certificado TLS"),
            Done::new(Status::Skipped).line(tr(
                "Esta edición no incluye el cliente RDP integrado: el certificado lo comprueba \
                 el cliente externo",
            )),
        ),
        None => rec.note(
            tr("Certificado TLS"),
            Done::new(Status::Skipped).line(tr(
                "Este equipo usa el cliente RDP externo, que comprueba el certificado por su \
                 cuenta",
            )),
        ),
    }
}

/// El certificado TLS del servidor RDP, frente al que se guardó al aceptarlo
/// (como al conectar con el cliente integrado).
#[cfg(feature = "rdp-integrado")]
async fn tls_certificate(stream: NetStream, host: &str, port: u16, peer: Option<IpAddr>) -> Done {
    use crate::trust::TrustStatus;
    let peer_ip = peer.unwrap_or(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
    let negotiated = tokio::time::timeout(
        NEGOTIATION_TIMEOUT,
        crate::rdp_client::tls_certificate(stream, host.to_string(), peer_ip),
    )
    .await;
    let tls_failed = (
        tr("La negociación TLS con el servidor no ha terminado."),
        tr("Comprueba que el servidor tiene un certificado y que admite TLS 1.2 o posterior."),
    );
    let (certificate, agreed) = match negotiated {
        Ok(Ok(found)) => found,
        Ok(Err(e)) => {
            return Done::new(Status::Fail)
                .line(v(format!("{e:#}")))
                .hint(tls_failed.0, tls_failed.1);
        }
        Err(_) => {
            return Done::new(Status::Fail)
                .line(trf!(
                    "El servidor no ha contestado en {secs} s",
                    secs = NEGOTIATION_TIMEOUT.as_secs()
                ))
                .hint(tls_failed.0, tls_failed.1);
        }
    };
    let fingerprint = crate::trust::fingerprint(&certificate);
    let file = crate::paths::tls_known_hosts_file();
    let done = Done::new(Status::Ok)
        .line(trf!("Acordado: {agreed}", agreed))
        .line(trf!("Huella del certificado: {fingerprint}", fingerprint));
    match crate::trust::check(&file, host, port, &fingerprint) {
        Ok(TrustStatus::Trusted) => done.line(tr("Coincide con el guardado")),
        Ok(TrustStatus::Unknown) => done
            .line(tr(
                "Nuevo: no hay ninguno guardado para este equipo; al conectar se te preguntará \
                 si confías en él",
            ))
            .hint(
                tr("Es la primera vez que este equipo se conecta a ese servidor RDP."),
                tr(
                    "Compara la huella con la que te dé el administrador del servidor antes de \
                     aceptarlo.",
                ),
            )
            .warned(),
        Ok(TrustStatus::Changed { expected }) => done
            .line(trf!(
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
            )
            .failed(),
        Err(e) => done.line(v(format!("{e:#}"))).failed(),
    }
}

#[cfg(not(feature = "rdp-integrado"))]
async fn tls_certificate(
    stream: NetStream,
    _host: &str,
    _port: u16,
    _peer: Option<IpAddr>,
) -> Done {
    drop(stream);
    Done::new(Status::Skipped).line(tr(
        "Esta edición no incluye el cliente RDP integrado: el certificado lo comprueba el \
         cliente externo",
    ))
}

/// FTP y FTPS: el saludo, el cifrado, el certificado, `FEAT` y, si se pide,
/// la autenticación y un canal de datos (véase [`super::ftp`]).
#[cfg(feature = "ftp")]
pub(super) use super::ftp::ftp;

/// FTP en la edición «SSH reforzada», que no lo tiene: se dice, tras ver
/// que el puerto contesta.
#[cfg(not(feature = "ftp"))]
pub(super) async fn ftp(
    reached: Reached,
    _session: &Session,
    _hop: Option<&Handle>,
    _plan: &Plan,
    _prompter: &crate::ssh::Prompter,
    rec: &Recorder,
) {
    drop(reached);
    rec.note(
        "FTP",
        Done::new(Status::Warn)
            .line(tr(
                "Esta edición («SSH reforzada») no tiene FTP: el puerto contesta, pero no se \
                 puede probar más ni conectar",
            ))
            .hint(
                tr("La edición «SSH reforzada» no incluye FTP ni TLS."),
                tr("Usa la edición completa de GodRemote para conectar con este equipo."),
            ),
    );
}

/// Puerto serie: que exista y que se pueda abrir con sus parámetros.
pub(super) async fn serial(session: &Session, rec: &Recorder) {
    let device = session.serial.device.trim().to_string();
    rec.section(trf!("Puerto serie: {device}", device));
    let open = rec.begin(tr("El puerto existe"));
    let ports = crate::serial::available_ports();
    let exists = if cfg!(windows) {
        ports.iter().any(|p| p.eq_ignore_ascii_case(&device))
    } else {
        std::path::Path::new(&device).exists()
    };
    if !exists {
        let mut done = Done::new(Status::Fail)
            .line(trf!("No se encuentra {device}", device))
            .hint(
                tr("El dispositivo no existe en este equipo: el adaptador no está conectado o tiene otro nombre."),
                tr("Conecta el adaptador y elige el puerto de la lista de la ficha del equipo."),
            );
        done = done.line(if ports.is_empty() {
            tr("Este equipo no ve ningún puerto serie").to_string()
        } else {
            trf!(
                "Puertos que se ven en este equipo: {ports}",
                ports = ports.join(", ")
            )
        });
        rec.end(open, done);
        return;
    }
    rec.end(open, Done::new(Status::Ok).line(device.clone()));
    let open = rec.begin(tr("Abrir el puerto"));
    let options = session.serial.clone();
    let opened = tokio::task::spawn_blocking(move || crate::serial::open(&options).map(drop)).await;
    let done = match opened {
        Ok(Ok(())) => Done::new(Status::Ok).line(trf!(
            "Abierto ({target}) y cerrado",
            target = session.target()
        )),
        Ok(Err(e)) => Done::new(Status::Fail).line(v(format!("{e:#}"))).hint(
            tr("El puerto existe, pero no se ha podido abrir."),
            tr(
                "Comprueba que ningún otro programa lo tiene abierto y que tienes permiso para \
                 usarlo (en Linux, el grupo dialout: sudo usermod -aG dialout $USER, y volver a \
                 entrar).",
            ),
        ),
        Err(e) => Done::new(Status::Fail).line(v(e)),
    };
    rec.end(open, done);
}
