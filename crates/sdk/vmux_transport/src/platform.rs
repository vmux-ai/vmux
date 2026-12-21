use std::io;
use std::path::Path;

use tokio::net::UnixStream;

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;

#[cfg(not(target_os = "macos"))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;

pub(crate) trait TransportPlatform {
    fn code_requirement(path: &Path) -> io::Result<String>;

    fn verify_peer_code(stream: &UnixStream, requirement: &str) -> io::Result<bool>;

    fn current_euid() -> Option<u32>;
}
