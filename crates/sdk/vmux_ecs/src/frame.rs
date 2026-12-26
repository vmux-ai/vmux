#[cfg(feature = "ui")]
use bevy_app::Last;
use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, Resource};

#[crate::system_set]
pub enum FrameSet {
    Input,
    Command,
    Sync,
    Io,
    Reconcile,
    Project,
}

#[derive(Resource)]
struct FrameScheduleInstalled;

pub struct FrameSchedulePlugin;

impl Plugin for FrameSchedulePlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<FrameScheduleInstalled>() {
            return;
        }
        app.insert_resource(FrameScheduleInstalled)
            .configure_sets(
                Update,
                (
                    FrameSet::Input,
                    FrameSet::Command,
                    FrameSet::Sync,
                    FrameSet::Io,
                    FrameSet::Reconcile,
                )
                    .chain(),
            )
            .configure_sets(
                Update,
                (vmux_task::TaskSet::all(), vmux_task::IoTaskSet::all()).in_set(FrameSet::Io),
            )
            .configure_sets(PostUpdate, FrameSet::Project);
        #[cfg(feature = "ui")]
        app.configure_sets(PostUpdate, crate::UiStateFlushSet.in_set(FrameSet::Project))
            .configure_sets(Last, crate::UiStateEmitSet.in_set(FrameSet::Project));
        #[cfg(feature = "store")]
        app.configure_sets(
            Update,
            (
                vmux_store::DocumentStoreSet::Collect,
                vmux_store::DocumentStoreSet::Sync,
                vmux_store::DocumentStoreSet::Dispatch,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            (
                vmux_store::DocumentStoreSet::Collect.in_set(FrameSet::Io),
                vmux_store::DocumentStoreSet::Sync.in_set(FrameSet::Reconcile),
                vmux_store::DocumentStoreSet::Dispatch.in_set(FrameSet::Reconcile),
            ),
        )
        .configure_sets(
            Update,
            (
                vmux_store::FileStoreSet::Collect,
                vmux_store::FileStoreSet::Admit,
                vmux_store::FileStoreSet::Dispatch,
            )
                .chain()
                .in_set(FrameSet::Io),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OperationPlugin, OperationSet, PipelinePlugin, PrimitivesPlugin};
    use bevy_ecs::prelude::ResMut;
    #[cfg(feature = "store")]
    use vmux_store::{DocumentStoreSet, FileStoreSet};

    #[derive(Resource, Default)]
    struct StageTrace(Vec<&'static str>);

    fn record(label: &'static str) -> impl FnMut(ResMut<StageTrace>) {
        move |mut trace: ResMut<StageTrace>| {
            trace.0.push(label);
        }
    }

    const EXPECTED_FRAME_ORDER: &[&str] =
        &["input", "command", "sync", "io", "reconcile", "project"];

    fn register_reversed_frame_probes(app: &mut App) {
        app.init_resource::<StageTrace>()
            .add_systems(PostUpdate, record("project").in_set(FrameSet::Project))
            .add_systems(Update, record("reconcile").in_set(FrameSet::Reconcile))
            .add_systems(Update, record("io").in_set(FrameSet::Io))
            .add_systems(Update, record("sync").in_set(FrameSet::Sync))
            .add_systems(Update, record("command").in_set(FrameSet::Command))
            .add_systems(Update, record("input").in_set(FrameSet::Input));
    }

    #[test]
    fn frame_set_executes_six_canonical_stages_in_strict_order() {
        let mut app = App::new();
        app.add_plugins((
            vmux_time::TimePlugin,
            FrameSchedulePlugin,
            PrimitivesPlugin,
            PipelinePlugin,
        ));
        register_reversed_frame_probes(&mut app);

        app.update();

        assert_eq!(app.world().resource::<StageTrace>().0, EXPECTED_FRAME_ORDER);
    }

    #[test]
    fn operation_and_task_sets_anchor_into_canonical_frame_phases() {
        let mut app = App::new();
        app.add_plugins((vmux_time::TimePlugin, PrimitivesPlugin, OperationPlugin))
            .init_resource::<StageTrace>()
            .add_systems(PostUpdate, record("project").in_set(FrameSet::Project))
            .add_systems(Update, record("reconcile").in_set(FrameSet::Reconcile))
            .add_systems(
                Update,
                record("io_task").in_set(vmux_task::IoTaskSet::all()),
            )
            .add_systems(Update, record("task").in_set(vmux_task::TaskSet::all()))
            .add_systems(Update, record("sync").in_set(FrameSet::Sync))
            .add_systems(Update, record("op_admit").in_set(OperationSet::Admit))
            .add_systems(Update, record("op_policy").in_set(OperationSet::Policy))
            .add_systems(Update, record("input").in_set(FrameSet::Input));

        app.update();

        let trace = &app.world().resource::<StageTrace>().0;
        let pos = |label: &str| {
            trace
                .iter()
                .position(|item| *item == label)
                .unwrap_or_else(|| panic!("missing stage {label}"))
        };
        assert!(pos("input") < pos("op_policy"));
        assert!(pos("op_policy") < pos("op_admit"));
        assert!(pos("op_admit") < pos("sync"));
        assert!(pos("sync") < pos("task"));
        assert!(pos("sync") < pos("io_task"));
        assert!(pos("task") < pos("reconcile"));
        assert!(pos("io_task") < pos("reconcile"));
        assert!(pos("reconcile") < pos("project"));
    }

    #[cfg(feature = "store")]
    #[test]
    fn document_and_file_store_sets_anchor_into_io_and_reconcile_phases() {
        let mut app = App::new();
        app.add_plugins((vmux_time::TimePlugin, PrimitivesPlugin))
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

    #[cfg(feature = "ui")]
    #[test]
    fn ui_state_flush_and_emit_sets_anchor_into_project_phase() {
        let mut app = App::new();
        app.add_plugins((vmux_time::TimePlugin, PrimitivesPlugin))
            .init_resource::<StageTrace>()
            .add_systems(Last, record("ui_emit").in_set(crate::UiStateEmitSet))
            .add_systems(
                PostUpdate,
                record("ui_flush").in_set(crate::UiStateFlushSet),
            )
            .add_systems(Update, record("reconcile").in_set(FrameSet::Reconcile));

        app.update();

        assert_eq!(
            app.world().resource::<StageTrace>().0,
            vec!["reconcile", "ui_flush", "ui_emit"]
        );
    }
}
