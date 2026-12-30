use std::io;
use std::path::Path;

use vmux_api::inspect::InspectRemoteRequest;

use super::{LiveInspectSockets, SocketQueryReply};

impl From<&Path> for LiveInspectSockets {
    fn from(_dir: &Path) -> Self {
        Self(Vec::new())
    }
}

impl TryFrom<(&Path, &InspectRemoteRequest)> for SocketQueryReply {
    type Error = String;

    fn try_from((_path, _request): (&Path, &InspectRemoteRequest)) -> Result<Self, String> {
        Err(io::Error::other("local inspect sockets require Unix").to_string())
    }
}
