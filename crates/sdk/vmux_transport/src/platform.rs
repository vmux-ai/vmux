use std::future::Future;
use std::io;
use std::path::Path;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

use crate::local_endpoint::PeerCredentials;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(unix)]
pub type LocalStream = tokio::net::UnixStream;
#[cfg(unix)]
pub(crate) type LocalReadHalf = tokio::net::unix::OwnedReadHalf;
#[cfg(unix)]
pub(crate) type LocalWriteHalf = tokio::net::unix::OwnedWriteHalf;

#[cfg(target_os = "windows")]
pub type LocalStream = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(target_os = "windows")]
pub(crate) type LocalReadHalf =
    tokio::io::ReadHalf<tokio::net::windows::named_pipe::NamedPipeClient>;
#[cfg(target_os = "windows")]
pub(crate) type LocalWriteHalf =
    tokio::io::WriteHalf<tokio::net::windows::named_pipe::NamedPipeClient>;

#[cfg(not(any(unix, target_os = "windows")))]
pub type LocalStream = tokio::io::DuplexStream;
#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) type LocalReadHalf = tokio::io::ReadHalf<tokio::io::DuplexStream>;
#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) type LocalWriteHalf = tokio::io::WriteHalf<tokio::io::DuplexStream>;

pub(crate) trait TransportPlatform {
    fn code_requirement(path: &Path) -> io::Result<String>;

    fn verify_peer_code(stream: &LocalStream, requirement: &str) -> io::Result<bool>;

    fn current_euid() -> Option<u32>;

    fn host_name() -> Option<String>;

    fn connect_socket(path: &Path) -> impl Future<Output = io::Result<LocalStream>> + Send;

    fn split_socket(stream: LocalStream) -> (LocalReadHalf, LocalWriteHalf);

    fn peer_cred(stream: &LocalStream) -> io::Result<PeerCredentials>;
}
