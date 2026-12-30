use std::path::PathBuf;

use vmux_api::inspect::InspectRemoteResponse;

#[cfg(all(unix, test))]
pub(crate) use unix::bind_private_for_test;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub(crate) struct LiveInspectSockets(pub(crate) Vec<(String, PathBuf)>);

pub(crate) struct SocketQueryReply(pub(crate) InspectRemoteResponse);
