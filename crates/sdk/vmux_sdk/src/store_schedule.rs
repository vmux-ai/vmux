use bevy_app::{App, Last, Plugin, Update};
use vmux_ecs::bevy_ecs::schedule::IntoScheduleConfigs;
use vmux_ecs::{FrameSet, ShutdownSet};
use vmux_store::{AutoSaveSet, DocumentStoreSet, FileStoreSet};

pub(crate) struct StoreSchedulePlugin;

impl Plugin for StoreSchedulePlugin {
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

#[cfg(test)]
mod tests {
    use bevy_app::{App, PostUpdate, Update};
    use bevy_ecs::prelude::{IntoScheduleConfigs, ResMut, Resource};
    use vmux_ecs::{FrameSet, PrimitivesPlugin};
    use vmux_store::{DocumentStoreSet, FileStoreSet};

    use super::StoreSchedulePlugin;

    #[derive(Resource, Default)]
    struct StageTrace(Vec<&'static str>);

    fn record(label: &'static str) -> impl FnMut(ResMut<StageTrace>) {
        move |mut trace: ResMut<StageTrace>| {
            trace.0.push(label);
        }
    }

    #[test]
    fn document_and_file_store_sets_anchor_into_io_and_reconcile_phases() {
        let mut app = App::new();
        app.add_plugins((PrimitivesPlugin, StoreSchedulePlugin))
            .init_resource::<StageTrace>()
            .add_systems(PostUpdate, record("project").in_set(FrameSet::Project))
            .add_systems(
                Update,
                record("doc_dispatch").in_set(DocumentStoreSet::Dispatch),
            )
            .add_systems(Update, record("doc_sync").in_set(DocumentStoreSet::Sync))
            .add_systems(
                Update,
                record("reconcile_persist")
                    .in_set(FrameSet::Reconcile)
                    .before(DocumentStoreSet::Sync),
            )
            .add_systems(
                Update,
                record("doc_collect").in_set(DocumentStoreSet::Collect),
            )
            .add_systems(
                Update,
                record("file_dispatch").in_set(FileStoreSet::Dispatch),
            )
            .add_systems(Update, record("file_admit").in_set(FileStoreSet::Admit))
            .add_systems(Update, record("file_collect").in_set(FileStoreSet::Collect))
            .add_systems(Update, record("sync").in_set(FrameSet::Sync));

        app.update();

        let trace = &app.world().resource::<StageTrace>().0;
        let pos = |label: &str| {
            trace
                .iter()
                .position(|item| *item == label)
                .unwrap_or_else(|| panic!("missing stage {label}"))
        };
        assert!(pos("sync") < pos("doc_collect"));
        assert!(pos("doc_collect") < pos("reconcile_persist"));
        assert!(pos("reconcile_persist") < pos("doc_sync"));
        assert!(pos("doc_sync") < pos("doc_dispatch"));
        assert!(pos("doc_dispatch") < pos("project"));
        assert!(pos("sync") < pos("file_collect"));
        assert!(pos("file_collect") < pos("file_admit"));
        assert!(pos("file_admit") < pos("file_dispatch"));
        assert!(pos("file_dispatch") < pos("reconcile_persist"));
    }
}
