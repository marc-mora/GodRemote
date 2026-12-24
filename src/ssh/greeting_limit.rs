//! El plazo del saludo SSH.
//!
//! russh espera sin límite a que el servidor conteste: contra un equipo que
//! acepta la conexión y se queda callado (saturado, un puerto que no es de SSH,
//! un cortafuegos que la da por buena) la pestaña se quedaría en «Conectando…»
//! para siempre. El plazo lo pone el propio flujo de bytes ([`Limited`]): cuando
//! se acaba, su lectura falla y russh cierra la conexión, también si quien la
//! pidió ya no la espera.
//!
//! Solo cuenta lo que se espera al servidor. La huella de un equipo nuevo se
//! pregunta durante el saludo, y mientras el usuario contesta no se lee nada: ese
//! rato no gasta plazo.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::{Instant, Sleep};

/// Lo que se espera a un servidor en todo el saludo: lo mismo que en el
/// diagnóstico. (Un equipo viejo puede tardar varios segundos en cada cuenta.)
pub const LIMIT: Duration = Duration::from_secs(30);

const WAITING: u8 = 0;
const DONE: u8 = 1;
const RAN_OUT: u8 = 2;

/// Cómo va el saludo de un flujo.
#[derive(Clone, Default)]
pub struct Greeted(Arc<AtomicU8>);

impl Greeted {
    /// `stream`, que solo espera `limit` mientras dure el saludo.
    pub fn limit<S>(&self, stream: S, limit: Duration) -> Limited<S> {
        Limited {
            stream,
            greeted: self.clone(),
            left: limit,
            waiting: None,
        }
    }

    /// El saludo ha terminado: desde aquí se espera lo que haga falta.
    pub fn done(&self) {
        self.settle(DONE);
    }

    /// El servidor no ha contestado a tiempo.
    pub fn ran_out(&self) -> bool {
        self.0.load(Ordering::Acquire) == RAN_OUT
    }

    /// Lo primero que pase es lo que vale.
    fn settle(&self, how: u8) -> bool {
        let settled = self
            .0
            .compare_exchange(WAITING, how, Ordering::AcqRel, Ordering::Acquire);
        settled.is_ok()
    }
}

/// Véase [`Greeted::limit`].
pub struct Limited<S> {
    stream: S,
    greeted: Greeted,
    /// Lo que queda por esperar.
    left: Duration,
    /// Desde cuándo se está esperando, y el aviso de que se acaba.
    waiting: Option<(Instant, Pin<Box<Sleep>>)>,
}

impl<S: AsyncRead + Unpin> AsyncRead for Limited<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut this.stream).poll_read(cx, buf);
        if this.greeted.0.load(Ordering::Acquire) != WAITING {
            this.waiting = None;
            return poll;
        }
        if poll.is_ready() {
            if let Some((since, _)) = this.waiting.take() {
                this.left = this.left.saturating_sub(since.elapsed());
            }
            return poll;
        }
        let left = this.left;
        let (_, timer) = this
            .waiting
            .get_or_insert_with(|| (Instant::now(), Box::pin(tokio::time::sleep(left))));
        ready!(timer.as_mut().poll(cx));
        if this.greeted.settle(RAN_OUT) {
            Poll::Ready(Err(std::io::ErrorKind::TimedOut.into()))
        } else {
            // Ha terminado justo ahora.
            Poll::Pending
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Limited<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.get_mut().stream).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[tokio::test]
    async fn only_the_wait_for_the_server_counts() {
        let (ours, mut theirs) = duplex(64);
        let greeted = Greeted::default();
        let mut stream = greeted.limit(ours, ms(400));
        let mut buf = [0; 4];
        theirs.write_all(b"hola").await.unwrap();
        stream.read_exact(&mut buf).await.unwrap();
        // Lo que tarde el usuario en contestar no se está leyendo.
        tokio::time::sleep(ms(700)).await;
        theirs.write_all(b"otra").await.unwrap();
        stream.read_exact(&mut buf).await.unwrap();
        assert!(!greeted.ran_out());
        // El servidor sí gasta, aunque vaya mandando algo de vez en cuando.
        let error = loop {
            let slow = async {
                tokio::time::sleep(ms(150)).await;
                theirs.write_all(b"poco").await.unwrap();
                std::future::pending::<()>().await
            };
            tokio::select! {
                read = stream.read_exact(&mut buf) => match read {
                    Ok(_) => {}
                    Err(e) => break e,
                },
                () = slow => {}
            }
        };
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert!(greeted.ran_out());
    }

    #[tokio::test]
    async fn after_the_greeting_there_is_no_limit() {
        let (ours, mut theirs) = duplex(64);
        let greeted = Greeted::default();
        let mut stream = greeted.limit(ours, ms(100));
        let mut buf = [0; 4];
        // (Se estaba esperando ya cuando ha terminado.)
        let read = stream.read_exact(&mut buf);
        let answer = async {
            tokio::time::sleep(ms(20)).await;
            greeted.done();
            tokio::time::sleep(ms(300)).await;
            theirs.write_all(b"hola").await.unwrap();
        };
        let (read, ()) = tokio::join!(read, answer);
        read.unwrap();
        assert_eq!(&buf, b"hola");
        assert!(!greeted.ran_out());
    }
}
