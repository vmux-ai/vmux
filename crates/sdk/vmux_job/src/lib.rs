use bevy_app::{App, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationPlugin, OperationSet};

pub use blocking::{
    BlockingPool, BlockingPools, BlockingRuntime, BlockingTask, CancelToken, Lane, SpawnError,
};
pub use task_plugin::{
    BlockingSubmit, BlockingTaskError, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    CancelBlockingGroup, CancellationGroup,
};
pub use vmux_ecs::JobWake;

pub mod blocking;
mod git;
mod handle;
mod platform;
pub mod process {
    pub use crate::platform::*;
}
mod task_plugin;

#[vmux_ecs::plugin(requires(OperationPlugin), resources(BlockingRuntime), configure)]
pub struct JobsPlugin;

impl JobsPlugin {
    fn configure(&self, app: &mut App) {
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

#[derive(Component)]
pub struct JobCapture;
