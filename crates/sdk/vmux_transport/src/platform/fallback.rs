use std::io;
use std::path::Path;

use tokio::net::UnixStream;

use super::TransportPlatform;
#[cfg(unix)]
use super::unix::UnixHost;

pub(crate) struct Host;

impl TransportPlatform for Host {
    type CodeRequirement = ();

    fn code_requirement(_path: &Path) -> io::Result<()> {
        Err(io::Error::other(
            "Desktop signing verification is unavailable",
        ))
    }

    fn verify_peer_code(_stream: &UnixStream, _requirement: &()) -> io::Result<bool> {
        Ok(false)
    }

    fn current_euid() -> Option<u32> {
        #[cfg(unix)]
        {
            Some(UnixHost::current_euid())
        }
        #[cfg(not(unix))]
        {
            None
        }
    }
}
