use std::future::{Future, IntoFuture};
use std::pin::Pin;

use tokio::net::UnixListener;
use tokio::sync::mpsc;

pub(crate) struct Listener {
    listener: UnixListener,
    connections: mpsc::UnboundedSender<tokio::net::UnixStream>,
    wake: mpsc::UnboundedSender<()>,
    shutdown: mpsc::Receiver<()>,
    exit: mpsc::Sender<()>,
}

impl Listener {
    pub(crate) fn new(
        listener: UnixListener,
        connections: mpsc::UnboundedSender<tokio::net::UnixStream>,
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
                                    _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => continue,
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
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            tracing::info!("server: drain complete, exiting");
            let _ = self.exit.send(()).await;
        })
    }
}
