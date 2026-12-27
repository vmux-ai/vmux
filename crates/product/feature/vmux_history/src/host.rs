#[cfg(feature = "host")]
use bevy_app::{App, Plugin};
pub use core::HistoryCorePlugin;
pub use prune::HistoryPrunePlugin;
pub use spawn::HistorySpawnPlugin;
#[cfg(feature = "host")]
pub use vmux_contract::event::HistoryOpenIntent;
#[cfg(feature = "host")]
use vmux_contract::store::WorkspaceStoredPlugin;
#[cfg(feature = "host")]
use vmux_contract::{TransitionType, Url, Visit, VisitCount, VisitedUrl};
#[cfg(feature = "host")]
use vmux_ecs::LastVisitedAt;
#[cfg(feature = "host")]
use vmux_ecs::page::HostedPage;
#[cfg(feature = "host")]
use vmux_feature::manifest::FeaturePlugin;

mod core;
pub mod prune;
#[cfg(feature = "host")]
pub mod query;
pub mod spawn;
#[cfg(feature = "host")]
mod state;

#[cfg(feature = "host")]
#[vmux_page::page]
pub struct HistoryPlugin;

#[cfg(feature = "host")]
impl Plugin for HistoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            WorkspaceStoredPlugin::<Visit>::default(),
            WorkspaceStoredPlugin::<Url>::default(),
            WorkspaceStoredPlugin::<VisitCount>::default(),
            WorkspaceStoredPlugin::<LastVisitedAt>::default(),
            WorkspaceStoredPlugin::<VisitedUrl>::default(),
            WorkspaceStoredPlugin::<TransitionType>::default(),
        ));
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::HistoryPage::plugin());
        app.add_plugins(
            vmux_ecs::page::PageManifestPlugin::new(Self::manifest())
                .hosted(HostedPage::page(Self::url(), "History")),
        )
        .add_plugins((
            HistoryCorePlugin,
            state::StatePlugin,
            query::HistoryQueryPlugin,
        ));
    }
}
