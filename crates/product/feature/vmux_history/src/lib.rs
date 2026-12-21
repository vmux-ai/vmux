pub use host::{HistoryCorePlugin, HistoryPrunePlugin, HistorySpawnPlugin};
#[cfg(feature = "host")]
pub use host::{HistoryOpenIntent, HistoryPlugin};
pub use vmux_ecs::event::RecordVisitRequest;
pub use vmux_ecs::{
    CreatedAt, LastActivatedAt, LastVisitedAt, TransitionType, UnixMillis, Url, Visit, VisitCount,
    VisitedUrl,
};

#[cfg(feature = "host")]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

pub mod event;
pub mod state;
#[cfg(feature = "ui")]
pub mod ui;

mod host;
