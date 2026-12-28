use std::io;
use std::path::Path;

#[cfg(not(unix))]
use tokio::io as tokio_io;
#[cfg(unix)]
use tokio::net::UnixStream;

#[cfg(unix)]
use crate::local_endpoint::PeerCredentials;

use super::{
    CodeRequirementText, CurrentEuid, LocalHostName, LocalPeerCredentials, LocalStream,
    PeerCodeVerification, PlatformQuery, SocketConnectFuture, SplitLocalSocket,
};

impl TryFrom<&Path> for CodeRequirementText {
    type Error = io::Error;

    fn try_from(_path: &Path) -> io::Result<Self> {
        Err(io::Error::other(
            "Desktop signing verification is unavailable",
        ))
    }
}

impl TryFrom<(&LocalStream, &str)> for PeerCodeVerification {
    type Error = io::Error;

    fn try_from((_stream, _requirement): (&LocalStream, &str)) -> io::Result<Self> {
        Ok(Self(false))
    }
}

impl From<PlatformQuery> for CurrentEuid {
    fn from(_: PlatformQuery) -> Self {
        #[cfg(unix)]
        {
            Self(Some(unsafe { libc::geteuid() }))
        }
        #[cfg(not(unix))]
        {
            Self(None)
        }
    }
}

impl From<PlatformQuery> for LocalHostName {
    fn from(_: PlatformQuery) -> Self {
        Self(None)
    }
}

impl From<&Path> for SocketConnectFuture {
    fn from(path: &Path) -> Self {
        #[cfg(unix)]
        {
            let path = path.to_path_buf();
            Self(Box::pin(async move { UnixStream::connect(path).await }))
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Self(Box::pin(async {
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "local service transport is unavailable on this platform",
                ))
            }))
        }
    }
}

impl From<LocalStream> for SplitLocalSocket {
    fn from(stream: LocalStream) -> Self {
        #[cfg(unix)]
        {
            let (read, write) = stream.into_split();
            Self(read, write)
        }
        #[cfg(not(unix))]
        {
            let (read, write) = tokio_io::split(stream);
            Self(read, write)
        }
    }
}

impl TryFrom<&LocalStream> for LocalPeerCredentials {
    type Error = io::Error;

    fn try_from(stream: &LocalStream) -> io::Result<Self> {
        #[cfg(unix)]
        {
            let credentials = stream.peer_cred()?;
            Ok(Self(PeerCredentials {
                uid: credentials.uid(),
                gid: Some(credentials.gid()),
                pid: credentials.pid().map(|pid| pid as u32),
            }))
        }
        #[cfg(not(unix))]
        {
            let _ = stream;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "local peer credentials are unavailable on this platform",
            ))
        }
    }
}
