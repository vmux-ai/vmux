use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio::time;

pub(crate) struct Listener {
    listener: UnixListener,
    connections: mpsc::UnboundedSender<UnixStream>,
    wake: mpsc::UnboundedSender<()>,
    shutdown: mpsc::Receiver<()>,
    exit: mpsc::Sender<()>,
}

impl Listener {
    pub(crate) fn new(
        listener: UnixListener,
        connections: mpsc::UnboundedSender<UnixStream>,
        wake: mpsc::UnboundedSender<()>,
        shutdown: mpsc::Receiver<()>,
        exit: mpsc::Sender<()>,
    ) -> Self {
        Self {
            listener,
            connections,
            wake,
            shutdown,
            exit,
        }
    }
}

impl IntoFuture for Listener {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            loop {
                tokio::select! {
                    accepted = self.listener.accept() => {
                        let (stream, _) = match accepted {
                            Ok(connection) => connection,
                            Err(error) => {
                                tracing::error!(%error, "accept error");
                                tokio::select! {
                                    _ = time::sleep(Duration::from_millis(50)) => continue,
                                    _ = self.shutdown.recv() => break,
                                }
                            }
                        };
                        if self.connections.send(stream).is_err() {
                            break;
                        }
                        let _ = self.wake.send(());
                    }
                    _ = self.shutdown.recv() => {
                        tracing::info!("server: drain signaled, closing listener");
                        break;
                    }
                }
            }
            time::sleep(Duration::from_millis(500)).await;
            tracing::info!("server: drain complete, exiting");
            let _ = self.exit.send(()).await;
        })
    }
}
