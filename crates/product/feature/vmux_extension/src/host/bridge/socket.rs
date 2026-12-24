use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

pub(super) struct BridgeListener(pub(super) TcpListener);

impl BridgeListener {
    pub(super) fn bind_loopback() -> Result<(Self, String), String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
        let endpoint = format!(
            "ws://{}",
            listener.local_addr().map_err(|error| error.to_string())?
        );
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        Ok((Self(listener), endpoint))
    }

    pub(super) fn accept_connection(&self) -> io::Result<(TcpStream, SocketAddr)> {
        self.0.accept()
    }
}

pub(super) struct BridgeStream<'a>(pub(super) &'a TcpStream);

impl BridgeStream<'_> {
    pub(super) fn configure_blocking(
        &self,
        read_timeout: Duration,
        write_timeout: Duration,
    ) -> Result<(), String> {
        self.0
            .set_nonblocking(false)
            .map_err(|error| error.to_string())?;
        self.0
            .set_read_timeout(Some(read_timeout))
            .map_err(|error| error.to_string())?;
        self.0
            .set_write_timeout(Some(write_timeout))
            .map_err(|error| error.to_string())
    }

    pub(super) fn set_bridge_read_timeout(&self, timeout: Option<Duration>) -> Result<(), String> {
        self.0
            .set_read_timeout(timeout)
            .map_err(|error| error.to_string())
    }

    pub(super) fn clone_stream(&self) -> Result<TcpStream, String> {
        self.0.try_clone().map_err(|error| error.to_string())
    }

    pub(super) fn shutdown_both(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}
