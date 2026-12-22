use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

pub(super) trait BridgeListener: Sized {
    fn bind_loopback() -> Result<(Self, String), String>;

    fn accept_connection(&self) -> io::Result<(TcpStream, SocketAddr)>;
}

impl BridgeListener for TcpListener {
    fn bind_loopback() -> Result<(Self, String), String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
        let endpoint = format!(
            "ws://{}",
            listener.local_addr().map_err(|error| error.to_string())?
        );
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        Ok((listener, endpoint))
    }

    fn accept_connection(&self) -> io::Result<(TcpStream, SocketAddr)> {
        self.accept()
    }
}

pub(super) trait BridgeStream {
    fn configure_blocking(
        &self,
        read_timeout: Duration,
        write_timeout: Duration,
    ) -> Result<(), String>;

    fn set_bridge_read_timeout(&self, timeout: Option<Duration>) -> Result<(), String>;

    fn clone_stream(&self) -> Result<TcpStream, String>;

    fn shutdown_both(&self);
}

impl BridgeStream for TcpStream {
    fn configure_blocking(
        &self,
        read_timeout: Duration,
        write_timeout: Duration,
    ) -> Result<(), String> {
        self.set_nonblocking(false)
            .map_err(|error| error.to_string())?;
        self.set_read_timeout(Some(read_timeout))
            .map_err(|error| error.to_string())?;
        self.set_write_timeout(Some(write_timeout))
            .map_err(|error| error.to_string())
    }

    fn set_bridge_read_timeout(&self, timeout: Option<Duration>) -> Result<(), String> {
        self.set_read_timeout(timeout)
            .map_err(|error| error.to_string())
    }

    fn clone_stream(&self) -> Result<TcpStream, String> {
        self.try_clone().map_err(|error| error.to_string())
    }

    fn shutdown_both(&self) {
        let _ = self.shutdown(Shutdown::Both);
    }
}
