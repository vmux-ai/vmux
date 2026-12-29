use std::fs::File;

#[cfg(feature = "clipboard")]
pub(crate) mod clipboard;
#[cfg(not(unix))]
mod fallback;
#[cfg(feature = "runner")]
pub(crate) mod runner;
#[cfg(unix)]
mod unix;

pub(crate) struct OpenedRegularFile(pub(crate) File);

#[cfg(all(host, feature = "host"))]
#[derive(Clone, Copy)]
pub(crate) struct NofollowNonblockFlags(pub(crate) ());
