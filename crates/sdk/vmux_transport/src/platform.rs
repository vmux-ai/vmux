use std::future::Future;
use std::io;
use std::pin::Pin;

#[cfg(not(any(unix, target_os = "windows")))]
use tokio::io::DuplexStream;
#[cfg(not(unix))]
use tokio::io::{ReadHalf, WriteHalf};
#[cfg(unix)]
use tokio::net::UnixStream;
#[cfg(unix)]
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
#[cfg(target_os = "windows")]
use tokio::net::windows::named_pipe::NamedPipeClient;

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
pub type LocalStream = UnixStream;
#[cfg(unix)]
pub(crate) type LocalReadHalf = OwnedReadHalf;
#[cfg(unix)]
pub(crate) type LocalWriteHalf = OwnedWriteHalf;

#[cfg(target_os = "windows")]
pub type LocalStream = NamedPipeClient;
#[cfg(target_os = "windows")]
pub(crate) type LocalReadHalf = ReadHalf<NamedPipeClient>;
#[cfg(target_os = "windows")]
pub(crate) type LocalWriteHalf = WriteHalf<NamedPipeClient>;

#[cfg(not(any(unix, target_os = "windows")))]
pub type LocalStream = DuplexStream;
#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) type LocalReadHalf = ReadHalf<DuplexStream>;
#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) type LocalWriteHalf = WriteHalf<DuplexStream>;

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
