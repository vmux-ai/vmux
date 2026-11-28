use bevy_app::{App, Plugin};
pub use prune::HistoryPrunePlugin;
#[cfg(feature = "host")]
pub use query::HistoryOpenIntent;
pub use spawn::HistorySpawnPlugin;
#[cfg(feature = "host")]
use vmux_ecs::page::HostedPage;
#[cfg(feature = "host")]
use vmux_ecs::store::StoreAppExt;
#[cfg(feature = "host")]
use vmux_ecs::{LastVisitedAt, TransitionType, Url, Visit, VisitCount, VisitedUrl};
#[cfg(feature = "host")]
use vmux_feature::manifest::FeaturePlugin;

pub mod prune;
#[cfg(feature = "host")]
pub mod query;
pub mod spawn;
#[cfg(feature = "host")]
mod state;

pub struct HistoryCorePlugin;

impl Plugin for HistoryCorePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((HistorySpawnPlugin, HistoryPrunePlugin));
    }
}

#[cfg(feature = "host")]
#[vmux_page::page]
pub struct HistoryPlugin;

#[cfg(feature = "host")]
impl Plugin for HistoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .register_stored::<Visit>()
            .register_stored::<Url>()
            .register_stored::<VisitCount>()
            .register_stored::<LastVisitedAt>()
            .register_stored::<VisitedUrl>()
            .register_stored::<TransitionType>();
        #[cfg(ui)]
        app.add_plugins(crate::ui::HistoryPage::plugin());
        app.add_plugins(
            Self::manifest()
                .plugin()
                .hosted(HostedPage::page(Self::url(), "History")),
        )
        .add_plugins((
            HistoryCorePlugin,
            state::StatePlugin,
            query::HistoryQueryPlugin,
        ));
    }
}
