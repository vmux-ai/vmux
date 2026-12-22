use std::future::Future;
use std::io;
use std::path::Path;

use crate::local_endpoint::PeerCredentials;

use super::{LocalReadHalf, LocalStream, LocalWriteHalf, TransportPlatform};

pub(crate) struct Host;

impl TransportPlatform for Host {
    fn code_requirement(_path: &Path) -> io::Result<String> {
        Err(io::Error::other(
            "Desktop signing verification is unavailable",
        ))
    }

    fn verify_peer_code(_stream: &LocalStream, _requirement: &str) -> io::Result<bool> {
        Ok(false)
    }

    fn current_euid() -> Option<u32> {
        #[cfg(unix)]
        {
            Some(unsafe { libc::geteuid() })
        }
        #[cfg(not(unix))]
        {
            None
        }
    }

    fn host_name() -> Option<String> {
        None
    }

    fn connect_socket(path: &Path) -> impl Future<Output = io::Result<LocalStream>> + Send {
        #[cfg(unix)]
        {
            let path = path.to_path_buf();
            async move { tokio::net::UnixStream::connect(path).await }
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            async {
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "local service transport is unavailable on this platform",
                ))
            }
        }
    }

    fn split_socket(stream: LocalStream) -> (LocalReadHalf, LocalWriteHalf) {
        #[cfg(unix)]
        {
            stream.into_split()
        }
        #[cfg(not(unix))]
        {
            tokio::io::split(stream)
        }
    }

    fn peer_cred(stream: &LocalStream) -> io::Result<PeerCredentials> {
        #[cfg(unix)]
        {
            let credentials = stream.peer_cred()?;
            Ok(PeerCredentials {
                uid: credentials.uid(),
                gid: Some(credentials.gid()),
                pid: credentials.pid().map(|pid| pid as u32),
            })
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
