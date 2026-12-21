#[cfg(feature = "host")]
use bevy_app::{App, Plugin};
pub use core::HistoryCorePlugin;
pub use prune::HistoryPrunePlugin;
pub use spawn::HistorySpawnPlugin;
#[cfg(feature = "host")]
pub use vmux_ecs::event::HistoryOpenIntent;
#[cfg(feature = "host")]
use vmux_ecs::page::HostedPage;
#[cfg(feature = "host")]
use vmux_ecs::store::StoreAppExt;
#[cfg(feature = "host")]
use vmux_ecs::{LastVisitedAt, TransitionType, Url, Visit, VisitCount, VisitedUrl};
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
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .register_stored::<Visit>()
            .register_stored::<Url>()
            .register_stored::<VisitCount>()
            .register_stored::<LastVisitedAt>()
            .register_stored::<VisitedUrl>()
            .register_stored::<TransitionType>();
        #[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
        app.add_plugins(crate::ui::HistoryPage::plugin());
        app.add_plugins(
            vmux_ecs::page::PageManifestOps(&Self::manifest())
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
