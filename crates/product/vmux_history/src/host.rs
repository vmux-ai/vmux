#[cfg(feature = "host")]
use std::marker::PhantomData;

#[cfg(feature = "host")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "host")]
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageWriter, Query, Single, With};
pub use core::HistoryCorePlugin;
pub use spawn::HistorySpawnPlugin;
#[cfg(feature = "host")]
use state::HistoryPageState;
#[cfg(feature = "host")]
pub use vmux_contract::event::HistoryOpenIntent;
#[cfg(feature = "host")]
use vmux_contract::store::WorkspaceStoredPlugin;
#[cfg(feature = "host")]
use vmux_contract::{TransitionType, Url, Visit, VisitCount, VisitedUrl};
#[cfg(feature = "host")]
use vmux_ecs::page::{HostedPage, PageHydrationPlugin, PageManifestPlugin};
#[cfg(feature = "host")]
use vmux_ecs::{
    LastVisitedAt, PageHydration, PageHydrationCompleted, PageHydrationSet, PageHydrationState,
};
#[cfg(feature = "host")]
use vmux_manifest::manifest::ManifestPlugin;

mod core;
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
            ManifestPlugin::new(crate::Feature::MANIFEST),
            WorkspaceStoredPlugin::<Visit>::default(),
            WorkspaceStoredPlugin::<Url>::default(),
            WorkspaceStoredPlugin::<VisitCount>::default(),
            WorkspaceStoredPlugin::<LastVisitedAt>::default(),
            WorkspaceStoredPlugin::<VisitedUrl>::default(),
            WorkspaceStoredPlugin::<TransitionType>::default(),
        ));
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::HistoryPage::plugin());
        app.add_plugins((
            PageManifestPlugin::new(Self::manifest())
                .hosted(HostedPage::page(Self::url(), "History")),
            PageHydrationPlugin::<HistoryPlugin>::from((Self::url(), true)),
        ))
        .add_plugins((
            HistoryCorePlugin,
            state::StatePlugin,
            query::HistoryQueryPlugin,
        ))
        .add_systems(Update, hydrate.in_set(PageHydrationSet::Hydrate));
    }
}

#[cfg(feature = "host")]
fn hydrate(
    pages: Query<(), With<HistoryPageState>>,
    mut hydration: Single<&mut PageHydration<HistoryPlugin>>,
    mut completed: MessageWriter<PageHydrationCompleted<HistoryPlugin>>,
) {
    match hydration.state {
        PageHydrationState::Dormant if !pages.is_empty() => {
            hydration.state = PageHydrationState::Active;
        }
        PageHydrationState::Hydrating => {
            completed.write(PageHydrationCompleted {
                marker: PhantomData,
            });
        }
        _ => {}
    }
}
