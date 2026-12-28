use std::future::Future;
use std::io;
use std::pin::Pin;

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

#[derive(Clone, Copy)]
pub(crate) struct PlatformQuery(pub(crate) ());

pub(crate) struct CodeRequirementText(pub(crate) String);

#[derive(Clone, Copy)]
pub(crate) struct PeerCodeVerification(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct CurrentEuid(pub(crate) Option<u32>);

pub(crate) struct LocalHostName(pub(crate) Option<String>);

pub(crate) struct SocketConnectFuture(
    pub(crate) Pin<Box<dyn Future<Output = io::Result<LocalStream>> + Send>>,
);

pub(crate) struct SplitLocalSocket(pub(crate) LocalReadHalf, pub(crate) LocalWriteHalf);

pub(crate) struct LocalPeerCredentials(pub(crate) PeerCredentials);
