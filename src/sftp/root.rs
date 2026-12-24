//! Abrir **como root** un fichero de un servidor fuera del explorador: en el
//! editor, en «Seguir» y en «Comparar», cuando se abre desde un panel con el
//! modo sudo encendido.
//!
//! De dónde sale la sesión de root ([`RootAccess::open`]), por este orden:
//!
//! 1. la que el panel ya tiene abierta, sin preguntar nada: mientras siga
//!    elevado, vale para todo lo que se abra desde él;
//! 2. si el modo se ha apagado, otra por la misma conexión;
//! 3. si la conexión ya no está, por una propia.
//!
//! En los dos últimos casos sudo puede pedir la contraseña, y la pregunta dice
//! para qué fichero es. Quien llama lo hace siempre porque se lo han pedido
//! (abrir, guardar, volver a seguir): aquí nada se eleva por su cuenta. Y no
//! hay segundo intento: si sudo dice que no, se cuenta y se acabó, que varios
//! fallos seguidos pueden bloquear la cuenta.

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use russh::Disconnect;
use tokio::sync::oneshot;

use super::fs::SftpFs;
use super::sudo::{RootSession, What, start};
use super::{SftpClient, SftpCmd};
use crate::i18n::tr;
use crate::ssh::{Endpoint, Prompter};

/// Cuánto se espera a que el explorador entregue lo suyo. Se le pide al
/// encender el modo, así que lo normal es que ya lo haya hecho.
const PANE_TIMEOUT: Duration = Duration::from_secs(10);

/// El enlace con un panel del explorador, para usar su sesión de root. Se
/// renueva cada vez que el panel enciende el modo sudo, y con él se enteran los
/// ficheros que ya estaban abiertos. No mantiene viva la conexión del panel: lo
/// que se le pide es ya una referencia débil, porque la respuesta puede quedarse
/// sin recoger mientras no se abra nada.
#[derive(Clone, Default)]
pub struct PaneLink(Arc<Mutex<Link>>);

#[derive(Default)]
struct Link {
    asked: Option<oneshot::Receiver<Weak<SftpFs>>>,
    fs: Weak<SftpFs>,
}

impl PaneLink {
    /// El panel acaba de encender el modo sudo con esta conexión.
    pub fn renew(&self, client: &SftpClient) {
        let (reply, asked) = oneshot::channel();
        if client.cmd.send(SftpCmd::LinkFs(reply)).is_ok()
            && let Ok(mut link) = self.0.lock()
        {
            link.asked = Some(asked);
        }
    }

    /// El sistema de ficheros del panel, si sigue abierto.
    async fn fs(&self) -> Option<Arc<SftpFs>> {
        let deadline = Instant::now() + PANE_TIMEOUT;
        loop {
            {
                let mut link = self.0.lock().ok()?;
                match link.asked.as_mut().map(oneshot::Receiver::try_recv) {
                    Some(Err(oneshot::error::TryRecvError::Empty)) if Instant::now() < deadline => {
                    }
                    Some(Ok(fs)) => {
                        link.asked = None;
                        link.fs = fs;
                        return link.fs.upgrade();
                    }
                    _ => return link.fs.upgrade(),
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// sudo no ha querido, o se ha cancelado su pregunta. No es la conexión: volver
/// a conectar no arregla nada.
#[derive(Debug)]
pub struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// Cómo abrir como root un fichero de un servidor.
#[derive(Clone)]
pub struct RootAccess {
    /// El panel desde el que se abrió.
    pane: PaneLink,
    /// Cómo conectar por cuenta propia si aquel ya no está.
    endpoint: Option<Box<Endpoint>>,
    what: What,
}

impl RootAccess {
    /// `path` y `host` son el fichero y su equipo, tal como se le nombran al
    /// usuario si hay que pedirle la contraseña.
    pub fn new(
        pane: PaneLink,
        endpoint: Option<Box<Endpoint>>,
        path: String,
        host: String,
    ) -> Self {
        Self {
            pane,
            endpoint,
            what: What {
                path: Some(path),
                host,
            },
        }
    }

    /// Una sesión de root, preguntando si hace falta. Si es sudo quien no
    /// quiere, el error es [`Refused`]. `save` recibe los secretos que se haya
    /// pedido guardar en el baúl al conectar.
    pub async fn open(
        &self,
        prompter: &Prompter,
        status: &(dyn Fn(String) + Send + Sync),
        save: &(dyn Fn(Vec<(String, String)>) + Send + Sync),
    ) -> Result<Arc<RootSession>> {
        status(tr("Abriendo como root…").into());
        if let Some(fs) = self.pane.fs().await
            && let Some(handle) = fs.handle.as_ref().filter(|handle| !handle.is_closed())
        {
            let lent = fs.sudo.lend(handle, prompter, &self.what).await;
            return lent.map_err(|e| refusal(e, handle.is_closed()));
        }
        let Some(endpoint) = &self.endpoint else {
            bail!(
                "{}",
                tr("La conexión de la pestaña de origen se ha cerrado")
            );
        };
        let connected = crate::ssh::connect_endpoint(endpoint, prompter, status).await?;
        if !connected.to_save.is_empty() {
            save(connected.to_save);
        }
        status(tr("Abriendo como root…").into());
        // (Con la sesión en marcha, la conexión dura lo que dure ella.)
        let handle = connected.handle;
        match start(&handle, prompter, &self.what).await {
            Ok(root) => Ok(Arc::new(root)),
            Err(e) => {
                let e = refusal(e, handle.is_closed());
                let _ = handle.disconnect(Disconnect::ByApplication, "", "es").await;
                Err(e)
            }
        }
    }
}

/// Un fallo al elevar: si la conexión sigue en pie, es cosa de sudo.
fn refusal(error: anyhow::Error, cut: bool) -> anyhow::Error {
    if cut {
        return error;
    }
    anyhow::Error::new(Refused(super::shown_error(&error)))
}
