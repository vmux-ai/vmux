#[cfg(feature = "host")]
pub use host::{ExplorerPlugin, StackExplorerVisibility};
#[cfg(feature = "host")]
pub use vmux_project::ProjectRoute;

#[cfg(feature = "host")]
pub const PROJECTS_ROOT: &str = "vmux://projects/";

#[cfg(feature = "host")]
#[vmux_manifest::manifest("vmux.ron")]
pub struct Feature;

#[cfg(feature = "host")]
pub mod host;
#[cfg(feature = "host")]
pub(crate) mod platform;
#[cfg(feature = "host")]
pub(crate) mod storage;
#[cfg(all(feature = "ui", feature = "host"))]
pub mod ui;
