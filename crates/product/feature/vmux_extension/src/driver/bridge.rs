use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

pub(crate) struct BridgeSocketDriver;

impl BridgeSocketDriver {
    pub(crate) fn bind_loopback() -> Result<(TcpListener, String), String> {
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

    pub(crate) fn accept(listener: &TcpListener) -> io::Result<(TcpStream, SocketAddr)> {
        listener.accept()
    }

    pub(crate) fn configure_blocking(
        stream: &TcpStream,
        read_timeout: Duration,
        write_timeout: Duration,
    ) -> Result<(), String> {
        stream
            .set_nonblocking(false)
            .map_err(|error| error.to_string())?;
        stream
            .set_read_timeout(Some(read_timeout))
            .map_err(|error| error.to_string())?;
        stream
            .set_write_timeout(Some(write_timeout))
            .map_err(|error| error.to_string())
    }

    pub(crate) fn set_read_timeout(
        stream: &TcpStream,
        timeout: Option<Duration>,
    ) -> Result<(), String> {
        stream
            .set_read_timeout(timeout)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn try_clone(stream: &TcpStream) -> Result<TcpStream, String> {
        stream.try_clone().map_err(|error| error.to_string())
    }

    pub(crate) fn shutdown(stream: &TcpStream) {
        let _ = stream.shutdown(Shutdown::Both);
    }
}
