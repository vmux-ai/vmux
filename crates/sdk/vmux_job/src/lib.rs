use bevy_ecs::prelude::*;
use vmux_ecs::OperationPlugin;
use vmux_ecs::time::TimePlugin;

pub use blocking::{
    BlockingPool, BlockingPools, BlockingRuntime, BlockingTask, CancelToken, Lane, SpawnError,
};
pub use schedule::JobSet;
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
mod schedule;
mod task_plugin;

#[vmux_ecs::plugin(
    requires(TimePlugin, OperationPlugin, schedule::JobSchedulePlugin),
    resources(BlockingRuntime)
)]
pub struct JobsPlugin;

#[derive(Component)]
pub struct JobCapture;
