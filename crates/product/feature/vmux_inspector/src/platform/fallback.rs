use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

use vmux_api::inspect::{InspectRemoteRequest, InspectRemoteResponse};

use crate::platform::InspectPlatform;

pub(crate) struct Host;

impl InspectPlatform for Host {
    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    fn discover_live_sockets(_dir: &Path) -> Vec<(String, PathBuf)> {
        Vec::new()
    }

    fn query_socket(
        _path: &Path,
        _request: &InspectRemoteRequest,
    ) -> Result<InspectRemoteResponse, String> {
        Err(std::io::Error::other("local inspect sockets require Unix").to_string())
    }
}
