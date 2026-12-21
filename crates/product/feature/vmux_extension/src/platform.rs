#[cfg(feature = "filesystem")]
use std::fs::{self, DirEntry};
#[cfg(any(feature = "filesystem", all(feature = "host", not(target_os = "ios"))))]
use std::io;
#[cfg(all(feature = "host", not(target_os = "ios")))]
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
#[cfg(any(feature = "filesystem", feature = "conformance"))]
use std::path::Path;
#[cfg(feature = "conformance")]
use std::path::PathBuf;
#[cfg(all(feature = "host", not(target_os = "ios")))]
use std::time::Duration;

#[cfg(all(feature = "host", not(target_os = "ios")))]
use vmux_path::AtomicFile;

#[cfg(all(
    feature = "host",
    not(target_os = "ios"),
    not(any(target_os = "macos", target_os = "linux"))
))]
pub use fallback::Host;
#[cfg(all(feature = "host", target_os = "linux"))]
pub use linux::Host;
#[cfg(all(feature = "host", target_os = "macos"))]
pub use macos::Host;

#[cfg(all(
    feature = "host",
    not(target_os = "ios"),
    not(any(target_os = "macos", target_os = "linux"))
))]
mod fallback;
#[cfg(all(feature = "host", target_os = "linux"))]
mod linux;
#[cfg(all(feature = "host", target_os = "macos"))]
mod macos;
#[cfg(all(feature = "host", unix, feature = "conformance"))]
mod unix;

#[cfg(all(feature = "host", not(target_os = "ios")))]
pub trait ExtensionPlatform {
    const PLATFORM_NAME: &'static str;

    fn supports_manager_page() -> bool;

    fn supports_native_popups() -> bool;
}

#[cfg(all(feature = "host", not(target_os = "ios"), feature = "conformance"))]
pub trait ConformancePlatform {
    fn vmux_data_dir(home: &Path, suffix: &Path) -> PathBuf;

    fn link_debug_cef_framework(home: &Path) -> Result<(), String>;

    fn secure_directory(path: &Path) -> Result<(), String>;

    fn secure_file(path: &Path) -> Result<(), String>;

    fn supports_process_signals() -> bool;

    fn terminate_process(pid: i32) -> Result<(), String>;

    fn kill_process(pid: i32) -> Result<(), String>;

    fn process_exists(pid: i32) -> bool;
}

#[cfg(feature = "filesystem")]
pub(crate) struct FsHost;

#[cfg(feature = "filesystem")]
pub(crate) trait ExtensionFsPlatform {
    fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        fs::remove_dir_all(path)
    }

    fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<u64> {
        fs::copy(from, to)
    }

    fn read_dir(path: impl AsRef<Path>) -> io::Result<Vec<io::Result<DirEntry>>> {
        Ok(fs::read_dir(path)?.collect())
    }

    #[cfg(all(feature = "host", not(target_os = "ios")))]
    fn write_regular_atomic(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
        let path = path.as_ref();
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_file() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "extension path must be a regular file",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        AtomicFile::write(path, contents.as_ref())
    }
}

#[cfg(feature = "filesystem")]
impl ExtensionFsPlatform for FsHost {}

#[cfg(all(feature = "host", not(target_os = "ios")))]
pub(crate) trait ExtensionSocketPlatform {
    fn bind_loopback() -> Result<(TcpListener, String), String> {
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

    fn accept(listener: &TcpListener) -> io::Result<(TcpStream, SocketAddr)> {
        listener.accept()
    }

    fn configure_blocking(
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

    fn set_read_timeout(stream: &TcpStream, timeout: Option<Duration>) -> Result<(), String> {
        stream
            .set_read_timeout(timeout)
            .map_err(|error| error.to_string())
    }

    fn try_clone(stream: &TcpStream) -> Result<TcpStream, String> {
        stream.try_clone().map_err(|error| error.to_string())
    }

    fn shutdown(stream: &TcpStream) {
        let _ = stream.shutdown(Shutdown::Both);
    }
}

#[cfg(all(feature = "host", not(target_os = "ios")))]
impl ExtensionSocketPlatform for Host {}
