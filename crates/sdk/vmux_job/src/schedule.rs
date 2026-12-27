use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{FrameSchedulePlugin, FrameSet, OperationSet};

pub(crate) struct JobSchedulePlugin;

impl Plugin for JobSchedulePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FrameSchedulePlugin)
            .configure_sets(
                Update,
                (JobSet::Submit, JobSet::Collect, JobSet::Apply)
                    .chain()
                    .after(OperationSet::Admit),
            )
            .configure_sets(
                Update,
                (
                    JobSet::Submit.in_set(FrameSet::Io),
                    JobSet::Collect.in_set(FrameSet::Io),
                    JobSet::Apply.in_set(FrameSet::Reconcile),
                ),
            )
            .configure_sets(PostUpdate, JobSet::Cleanup.after(OperationSet::Finish));
    }
}

#[vmux_ecs::system_set]
pub enum JobSet {
    Submit,
    Collect,
    Apply,
    Cleanup,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::JobsPlugin;
    use vmux_ecs::time::TimePlugin;

    #[derive(Resource, Default)]
    struct StageTrace(Vec<&'static str>);

    fn record(label: &'static str) -> impl FnMut(ResMut<StageTrace>) {
        move |mut trace: ResMut<StageTrace>| {
            trace.0.push(label);
        }
    }

    #[test]
    fn job_sets_anchor_onto_canonical_frame_phases_after_operation_admit() {
        let mut app = App::new();
        app.add_plugins((TimePlugin, JobsPlugin))
            .init_resource::<StageTrace>()
            .add_systems(PostUpdate, record("project").in_set(FrameSet::Project))
            .add_systems(Update, record("job_apply").in_set(JobSet::Apply))
            .add_systems(Update, record("job_collect").in_set(JobSet::Collect))
            .add_systems(Update, record("job_submit").in_set(JobSet::Submit))
            .add_systems(Update, record("sync").in_set(FrameSet::Sync))
            .add_systems(Update, record("op_admit").in_set(OperationSet::Admit))
            .add_systems(Update, record("op_policy").in_set(OperationSet::Policy))
            .add_systems(Update, record("input").in_set(FrameSet::Input));

        app.update();

        assert_eq!(
            app.world().resource::<StageTrace>().0,
            vec![
                "input",
                "op_policy",
                "op_admit",
                "sync",
                "job_submit",
                "job_collect",
                "job_apply",
                "project",
            ]
        );
    }
}
