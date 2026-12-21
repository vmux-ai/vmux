use std::fmt::Debug;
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

pub(crate) type PlatformCodeRequirement = <Host as TransportPlatform>::CodeRequirement;

pub(crate) trait TransportPlatform {
    type CodeRequirement: Clone + Debug;

    fn code_requirement(path: &Path) -> io::Result<Self::CodeRequirement>;

    fn verify_peer_code(
        stream: &UnixStream,
        requirement: &Self::CodeRequirement,
    ) -> io::Result<bool>;

    fn current_euid() -> Option<u32>;
}
