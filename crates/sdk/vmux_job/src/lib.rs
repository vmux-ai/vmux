use bevy_app::{App, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{OperationPlugin, OperationSet, OperationTarget};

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
#[allow(dead_code)]
mod win32_spec;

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

#[derive(SystemParam)]
pub struct ActiveJobCaptures<'w, 's> {
    captures: Query<'w, 's, &'static OperationTarget, With<JobCapture>>,
}

impl ActiveJobCaptures<'_, '_> {
    pub fn contains(&self, operation: Entity) -> bool {
        self.captures
            .iter()
            .any(|target| target.entity() == operation)
    }

    pub fn count(&self) -> usize {
        self.captures.iter().count()
    }

    pub fn is_empty(&self) -> bool {
        self.captures.is_empty()
    }
}
