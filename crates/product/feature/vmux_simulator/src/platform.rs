use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::process::{Child, Command, ExitStatus};
use std::time::Duration;

use bevy_app::App;

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::Host;
pub(crate) use hid::HidBrokerPlatform;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
pub(crate) use media::SimulatorMediaPlatform;

#[cfg(not(target_os = "macos"))]
mod fallback;
mod hid;
#[cfg(target_os = "macos")]
mod macos;
mod media;
#[cfg(unix)]
mod unix;

impl HidBrokerPlatform for Host {}

impl SimulatorMediaPlatform for Host {}

pub(crate) trait SimulatorPlatform {
    fn supports_core_simulator() -> bool;

    fn register_ui(app: &mut App);

    fn set_hardware_keyboard(udid: &str, enabled: bool) -> Result<(), String>;

    fn interrupt_child(child: &Child);

    fn was_interrupted(status: ExitStatus) -> bool;

    fn kill_process_group(child: &Child);

    fn configure_process_group(command: &mut Command);

    fn bind_loopback() -> io::Result<(TcpListener, u16)> {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok((listener, port))
    }

    fn accept_socket(listener: &TcpListener) -> io::Result<Option<TcpStream>> {
        match listener.accept() {
            Ok((socket, _)) => Ok(Some(socket)),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn set_socket_blocking(socket: &TcpStream) -> io::Result<()> {
        socket.set_nonblocking(false)
    }

    fn set_socket_nodelay(socket: &TcpStream) {
        let _ = socket.set_nodelay(true);
    }

    fn set_socket_read_timeout(socket: &TcpStream, timeout: Option<Duration>) -> io::Result<()> {
        socket.set_read_timeout(timeout)
    }

    fn set_socket_write_timeout(socket: &TcpStream, timeout: Option<Duration>) -> io::Result<()> {
        socket.set_write_timeout(timeout)
    }
}
