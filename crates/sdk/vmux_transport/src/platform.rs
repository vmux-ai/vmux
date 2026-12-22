use std::future::Future;
use std::io;
use std::path::Path;

use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;

#[cfg(not(target_os = "macos"))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;

pub(crate) trait TransportPlatform {
    fn code_requirement(path: &Path) -> io::Result<String>;

    fn verify_peer_code(stream: &UnixStream, requirement: &str) -> io::Result<bool>;

    fn current_euid() -> Option<u32>;

    fn connect_socket(path: &Path) -> impl Future<Output = io::Result<UnixStream>> + Send {
        UnixStream::connect(path)
    }

    fn split_socket(stream: UnixStream) -> (OwnedReadHalf, OwnedWriteHalf) {
        stream.into_split()
    }

    fn peer_cred(stream: &UnixStream) -> io::Result<(u32, Option<u32>)> {
        let credentials = stream.peer_cred()?;
        Ok((credentials.uid(), credentials.pid().map(|pid| pid as u32)))
    }
}
