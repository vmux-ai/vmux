pub use host::{HistoryCorePlugin, HistoryPrunePlugin, HistorySpawnPlugin};
#[cfg(feature = "host")]
pub use host::{HistoryOpenIntent, HistoryPlugin};
pub use vmux_contract::event::RecordVisitRequest;
pub use vmux_contract::{TransitionType, Url, Visit, VisitCount, VisitedUrl};
pub use vmux_ecs::{CreatedAt, LastActivatedAt, LastVisitedAt, UnixMillis};

#[cfg(feature = "host")]
#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;

pub mod event;
pub mod state;
#[cfg(feature = "ui")]
pub mod ui;

mod host;
