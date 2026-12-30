use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::time::Duration;

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{PlatformSimulatorUiPlugin, SUPPORTS_CORE_SIMULATOR};
#[cfg(test)]
pub(crate) use hid::HID_BASE_READ_TIMEOUT;
pub(crate) use hid::HidBrokerStarted;
#[cfg(target_os = "macos")]
pub(crate) use macos::{PlatformSimulatorUiPlugin, SUPPORTS_CORE_SIMULATOR};

#[cfg(not(target_os = "macos"))]
mod fallback;
mod hid;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;

pub(crate) struct HardwareKeyboardConfigured(pub(crate) ());

pub(crate) struct ChildInterrupted(pub(crate) ());

pub(crate) struct InterruptedStatus(pub(crate) bool);

pub(crate) struct ProcessGroupKilled(pub(crate) ());

pub(crate) struct ProcessGroupConfigured(pub(crate) ());

pub(crate) struct LoopbackListener(pub(crate) (TcpListener, u16));

impl TryFrom<()> for LoopbackListener {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self((listener, port)))
    }
}

pub(crate) struct AcceptedSocket(pub(crate) Option<TcpStream>);

impl TryFrom<&TcpListener> for AcceptedSocket {
    type Error = io::Error;

    fn try_from(listener: &TcpListener) -> io::Result<Self> {
        match listener.accept() {
            Ok((socket, _)) => Ok(Self(Some(socket))),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(Self(None)),
            Err(error) => Err(error),
        }
    }
}

pub(crate) struct SocketBlocking(pub(crate) ());

impl TryFrom<&TcpStream> for SocketBlocking {
    type Error = io::Error;

    fn try_from(socket: &TcpStream) -> io::Result<Self> {
        socket.set_nonblocking(false)?;
        Ok(Self(()))
    }
}

pub(crate) struct SocketNodelay(pub(crate) ());

impl From<&TcpStream> for SocketNodelay {
    fn from(socket: &TcpStream) -> Self {
        let _ = socket.set_nodelay(true);
        Self(())
    }
}

pub(crate) struct SocketReadTimeout(pub(crate) ());

impl TryFrom<(&TcpStream, Option<Duration>)> for SocketReadTimeout {
    type Error = io::Error;

    fn try_from((socket, timeout): (&TcpStream, Option<Duration>)) -> io::Result<Self> {
        socket.set_read_timeout(timeout)?;
        Ok(Self(()))
    }
}

pub(crate) struct SocketWriteTimeout(pub(crate) ());

impl TryFrom<(&TcpStream, Option<Duration>)> for SocketWriteTimeout {
    type Error = io::Error;

    fn try_from((socket, timeout): (&TcpStream, Option<Duration>)) -> io::Result<Self> {
        socket.set_write_timeout(timeout)?;
        Ok(Self(()))
    }
}
