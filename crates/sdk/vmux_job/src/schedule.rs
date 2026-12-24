use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationSet;

pub(crate) struct JobSchedulePlugin;

impl Plugin for JobSchedulePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (JobSet::Submit, JobSet::Collect, JobSet::Apply)
                .chain()
                .after(OperationSet::Admit),
        )
        .configure_sets(PostUpdate, JobSet::Cleanup);
    }
}

#[vmux_ecs::system_set]
pub enum JobSet {
    Submit,
    Collect,
    Apply,
    Cleanup,
}
