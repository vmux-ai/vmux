use std::path::Path;

use tokio::net::UnixStream;

use crate::platform::{Host, PlatformCodeRequirement, TransportPlatform};

pub(crate) struct ServiceSocketDriver;

impl ServiceSocketDriver {
    pub(crate) async fn connect(path: &Path) -> std::io::Result<UnixStream> {
        UnixStream::connect(path).await
    }

    pub(crate) fn into_split(
        stream: UnixStream,
    ) -> (
        tokio::net::unix::OwnedReadHalf,
        tokio::net::unix::OwnedWriteHalf,
    ) {
        stream.into_split()
    }

    pub(crate) fn peer_cred(stream: &UnixStream) -> std::io::Result<(u32, Option<u32>)> {
        let credentials = stream.peer_cred()?;
        Ok((credentials.uid(), credentials.pid().map(|pid| pid as u32)))
    }

    pub(crate) fn code_requirement(path: &Path) -> std::io::Result<PlatformCodeRequirement> {
        Host::code_requirement(path)
    }

    pub(crate) fn verify_peer_code(
        stream: &UnixStream,
        requirement: &PlatformCodeRequirement,
    ) -> std::io::Result<bool> {
        Host::verify_peer_code(stream, requirement)
    }
}
