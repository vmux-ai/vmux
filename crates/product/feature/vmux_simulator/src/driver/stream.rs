use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::time::Duration;

pub(crate) struct StreamSocketDriver;

impl StreamSocketDriver {
    pub(crate) fn bind_loopback() -> io::Result<(TcpListener, u16)> {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok((listener, port))
    }

    pub(crate) fn accept(listener: &TcpListener) -> io::Result<Option<TcpStream>> {
        match listener.accept() {
            Ok((socket, _)) => Ok(Some(socket)),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn set_blocking(socket: &TcpStream) -> io::Result<()> {
        socket.set_nonblocking(false)
    }

    pub(crate) fn set_nodelay(socket: &TcpStream) {
        let _ = socket.set_nodelay(true);
    }

    pub(crate) fn set_read_timeout(
        socket: &TcpStream,
        timeout: Option<Duration>,
    ) -> io::Result<()> {
        socket.set_read_timeout(timeout)
    }

    pub(crate) fn set_write_timeout(
        socket: &TcpStream,
        timeout: Option<Duration>,
    ) -> io::Result<()> {
        socket.set_write_timeout(timeout)
    }
}
