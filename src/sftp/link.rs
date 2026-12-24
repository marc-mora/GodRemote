//! Enterarse de que una sesión SFTP se ha acabado sin tener que pedirle nada:
//! así el explorador dice enseguida que se ha caído, en vez de descubrirlo al
//! abrir una carpeta.
//!
//! La sesión va por un canal de la conexión SSH, y lo que se lee de él llega a
//! su final tanto si el servidor lo cierra (se ha parado su `sftp-server`)
//! como si la conexión se corta o deja de contestar y el keepalive la da por
//! muerta. Ese final es lo que se anota aquí.

use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, ReadBuf};
use tokio::sync::{mpsc, watch};

use super::SftpCmd;

/// El lado de una sesión por el que se lee: anota su final.
pub(super) struct Listening<R> {
    inner: R,
    over: watch::Sender<bool>,
}

impl<R> Listening<R> {
    pub(super) fn new(inner: R) -> (Self, Ended) {
        let (over, ended) = watch::channel(false);
        (Self { inner, over }, Ended(ended))
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for Listening<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let (before, room) = (buf.filled().len(), buf.remaining() > 0);
        let polled = Pin::new(&mut this.inner).poll_read(cx, buf);
        let over = match &polled {
            Poll::Ready(Ok(())) => room && buf.filled().len() == before,
            Poll::Ready(Err(_)) => true,
            Poll::Pending => false,
        };
        if over {
            this.over.send_replace(true);
        }
        polled
    }
}

/// Si quien se da cuenta del corte es el lado que escribe (en mitad de una
/// subida, por ejemplo), la sesión se deja sin llegar a leer su final.
impl<R> Drop for Listening<R> {
    fn drop(&mut self) {
        self.over.send_replace(true);
    }
}

/// El aviso de que la sesión se ha acabado.
#[derive(Clone)]
pub(super) struct Ended(watch::Receiver<bool>);

impl Ended {
    /// Ya se ha acabado.
    pub(super) fn now(&self) -> bool {
        *self.0.borrow()
    }

    pub(super) async fn wait(&mut self) {
        let _ = self.0.wait_for(|over| *over).await;
    }
}

/// La siguiente orden de la vista, o `None` si no hay más que atender: se ha
/// cerrado la pestaña o se ha acabado la sesión (`ended`; en FTP no hay forma
/// de saberlo). Lo que quedara en la cola al caerse no se intenta: fallaría
/// orden tras orden.
pub(super) async fn next_command(
    commands: &mut mpsc::UnboundedReceiver<SftpCmd>,
    ended: &mut Option<Ended>,
) -> Option<SftpCmd> {
    let over = async {
        match ended {
            Some(ended) => ended.wait().await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        biased;
        () = over => None,
        command = commands.recv() => command,
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// El aviso llega cuando se acaba lo que se lee, no antes, y con él lo
    /// que quedara por atender se deja.
    #[tokio::test]
    async fn the_end_of_the_session_is_noticed_and_stops_the_commands() {
        let (near, mut far) = tokio::io::duplex(64);
        let (mut reader, ended) = Listening::new(near);
        far.write_all(b"hola").await.unwrap();
        let mut buf = [0; 16];
        assert_eq!(reader.read(&mut buf).await.unwrap(), 4);
        // Una lectura sin sitio donde poner nada no es el final.
        assert_eq!(reader.read(&mut []).await.unwrap(), 0);
        assert!(!ended.now());

        let (send, mut commands) = mpsc::unbounded_channel();
        let mut watching = Some(ended.clone());
        send.send(SftpCmd::Cancel(1)).unwrap();
        let next = next_command(&mut commands, &mut watching).await;
        assert!(matches!(next, Some(SftpCmd::Cancel(1))));

        drop(far);
        assert_eq!(reader.read(&mut buf).await.unwrap(), 0);
        assert!(ended.now());
        send.send(SftpCmd::Cancel(2)).unwrap();
        assert!(next_command(&mut commands, &mut watching).await.is_none());

        // Una sesión que se deja sin haber leído su final también se ha
        // acabado: la ha cortado el lado que escribe.
        let (near, _far) = tokio::io::duplex(64);
        let (reader, ended) = Listening::new(near);
        assert!(!ended.now());
        drop(reader);
        assert!(ended.now());
        let next = next_command(&mut commands, &mut Some(ended.clone())).await;
        assert!(next.is_none());

        // Sin sesión que vigilar (FTP), solo se acaba al cerrar la pestaña.
        let next = next_command(&mut commands, &mut None).await;
        assert!(matches!(next, Some(SftpCmd::Cancel(2))));
        drop(send);
        assert!(next_command(&mut commands, &mut None).await.is_none());
    }
}
