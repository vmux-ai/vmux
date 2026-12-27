use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::IntoScheduleConfigs;
use vmux_ecs::{FrameSet, ShutdownSet};
use vmux_store::{AutoSaveSet, DocumentStoreSet, FileStoreSet};

pub struct StoreSchedulePlugin;

impl Plugin for StoreSchedulePlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                DocumentStoreSet::Collect,
                DocumentStoreSet::Sync,
                DocumentStoreSet::Dispatch,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            (
                DocumentStoreSet::Collect.in_set(FrameSet::Io),
                DocumentStoreSet::Sync.in_set(FrameSet::Reconcile),
                DocumentStoreSet::Dispatch.in_set(FrameSet::Reconcile),
            ),
        )
        .configure_sets(
            Update,
            (
                FileStoreSet::Collect,
                FileStoreSet::Admit,
                FileStoreSet::Dispatch,
            )
                .chain()
                .in_set(FrameSet::Io),
        )
        .configure_sets(Last, ShutdownSet::Request.before(AutoSaveSet::Flush));
    }
}
