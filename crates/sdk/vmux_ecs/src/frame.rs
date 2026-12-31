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
                (
                    crate::task::TaskSet::default(),
                    crate::task::AsyncIoTaskSet::all(),
                )
                    .in_set(FrameSet::Io),
            )
            .configure_sets(PostUpdate, FrameSet::Project);
        #[cfg(feature = "ui")]
        app.configure_sets(PostUpdate, crate::UiStateFlushSet.in_set(FrameSet::Project))
            .configure_sets(Last, crate::UiStateEmitSet.in_set(FrameSet::Project));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OperationPlugin, OperationSet, PipelinePlugin, PrimitivesPlugin};
    use bevy_ecs::prelude::ResMut;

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
                record("io_task").in_set(crate::task::AsyncIoTaskSet::all()),
            )
            .add_systems(
                Update,
                record("task").in_set(crate::task::TaskSet::default()),
            )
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
