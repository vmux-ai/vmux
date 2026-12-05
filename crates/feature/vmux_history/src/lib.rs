#[cfg(host)]
pub use host::{HistoryCorePlugin, HistoryPrunePlugin, HistorySpawnPlugin};
#[cfg(all(host, feature = "host"))]
pub use host::{HistoryOpenIntent, HistoryPlugin};
pub use vmux_api::history as event;
#[cfg(host)]
pub use vmux_ecs::event::RecordVisitRequest;
#[cfg(host)]
pub use vmux_ecs::{
    CreatedAt, LastActivatedAt, LastVisitedAt, TransitionType, UnixMillis, Url, Visit, VisitCount,
    VisitedUrl,
};

#[cfg(all(host, feature = "host"))]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

pub mod state;
#[cfg(all(ui, feature = "host"))]
pub mod ui;

#[cfg(host)]
mod host;
