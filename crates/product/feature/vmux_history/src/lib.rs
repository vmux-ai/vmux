#[cfg(not(target_os = "ios"))]
pub use host::{HistoryCorePlugin, HistoryPrunePlugin, HistorySpawnPlugin};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use host::{HistoryOpenIntent, HistoryPlugin};
pub use vmux_api::history as event;
#[cfg(not(target_os = "ios"))]
pub use vmux_ecs::event::RecordVisitRequest;
#[cfg(not(target_os = "ios"))]
pub use vmux_ecs::{
    CreatedAt, LastActivatedAt, LastVisitedAt, TransitionType, UnixMillis, Url, Visit, VisitCount,
    VisitedUrl,
};

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

pub mod state;
#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
pub mod ui;

#[cfg(not(target_os = "ios"))]
mod host;
