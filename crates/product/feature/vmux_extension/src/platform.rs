#[cfg(feature = "host")]
use std::io;
#[cfg(feature = "host")]
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
#[cfg(feature = "conformance")]
use std::path::PathBuf;
#[cfg(feature = "host")]
use std::time::Duration;

#[cfg(all(
    feature = "host",
    feature = "conformance",
    not(any(target_os = "macos", target_os = "linux"))
))]
pub use fallback::SUPPORTS_PROCESS_SIGNALS;
#[cfg(all(feature = "host", not(any(target_os = "macos", target_os = "linux"))))]
pub use fallback::{PLATFORM_NAME, SUPPORTS_MANAGER_PAGE, SUPPORTS_NATIVE_POPUPS};
#[cfg(all(feature = "host", feature = "conformance", target_os = "linux"))]
pub use linux::SUPPORTS_PROCESS_SIGNALS;
#[cfg(all(feature = "host", target_os = "linux"))]
pub use linux::{PLATFORM_NAME, SUPPORTS_MANAGER_PAGE, SUPPORTS_NATIVE_POPUPS};
#[cfg(all(feature = "host", feature = "conformance", target_os = "macos"))]
pub use macos::SUPPORTS_PROCESS_SIGNALS;
#[cfg(all(feature = "host", target_os = "macos"))]
pub use macos::{PLATFORM_NAME, SUPPORTS_MANAGER_PAGE, SUPPORTS_NATIVE_POPUPS};

#[cfg(all(feature = "host", not(any(target_os = "macos", target_os = "linux"))))]
mod fallback;
#[cfg(all(feature = "host", target_os = "linux"))]
mod linux;
#[cfg(all(feature = "host", target_os = "macos"))]
mod macos;
#[cfg(all(feature = "host", unix, feature = "conformance"))]
mod unix;

#[cfg(feature = "host")]
pub(crate) struct BridgeListener(pub(crate) TcpListener);

#[cfg(feature = "host")]
impl BridgeListener {
    pub(crate) fn bind_loopback() -> Result<(Self, String), String> {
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

    pub(crate) fn accept_connection(&self) -> io::Result<(TcpStream, SocketAddr)> {
        self.0.accept()
    }
}

#[cfg(feature = "host")]
pub(crate) struct BridgeStream<'a>(pub(crate) &'a TcpStream);

#[cfg(feature = "host")]
impl BridgeStream<'_> {
    pub(crate) fn configure_blocking(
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

    pub(crate) fn set_bridge_read_timeout(&self, timeout: Option<Duration>) -> Result<(), String> {
        self.0
            .set_read_timeout(timeout)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn clone_stream(&self) -> Result<TcpStream, String> {
        self.0.try_clone().map_err(|error| error.to_string())
    }

    pub(crate) fn shutdown_both(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

#[cfg(all(feature = "host", feature = "conformance"))]
pub struct VmuxDataDir(pub PathBuf);

#[cfg(all(feature = "host", feature = "conformance"))]
pub struct DebugCefFrameworkLinked(pub ());

#[cfg(all(feature = "host", feature = "conformance"))]
pub struct ProcessTerminated(pub ());

#[cfg(all(feature = "host", feature = "conformance"))]
pub struct ProcessKilled(pub ());

#[cfg(all(feature = "host", feature = "conformance"))]
pub struct ProcessExists(pub bool);
