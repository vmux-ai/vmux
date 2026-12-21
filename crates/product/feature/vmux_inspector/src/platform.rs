use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

use vmux_api::inspect::{InspectRemoteRequest, InspectRemoteResponse};

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;
#[cfg(all(unix, test))]
pub(crate) use unix::bind_private_for_test;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub(crate) trait InspectPlatform {
    fn apply_regular_read_flags(options: &mut OpenOptions);
    fn discover_live_sockets(dir: &Path) -> Vec<(String, PathBuf)>;
    fn query_socket(
        path: &Path,
        request: &InspectRemoteRequest,
    ) -> Result<InspectRemoteResponse, String>;
}
