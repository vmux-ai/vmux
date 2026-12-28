use bevy_ecs::prelude::*;
use vmux_ecs::OperationPlugin;
use vmux_ecs::time::TimePlugin;

pub use async_task::{
    AsyncTaskCompleted, AsyncTaskError, AsyncTaskFailed, AsyncTaskPlugin, AsyncTaskSet,
    PendingAsyncTask, RunningAsyncTask,
};
pub use blocking::{
    BlockingPool, BlockingPools, BlockingRuntime, BlockingTask, CancelToken, Lane, SpawnError,
};
pub use lease::{
    AcquireLeaseRequest, LeaseDenialReason, LeaseDenied, LeaseExpired, LeaseExpiry, LeaseGranted,
    LeaseHolder, LeaseKey, LeasePlugin, LeaseSet, LeaseState, ReleaseLeaseRequest,
    RenewLeaseRequest,
};
pub use retry::{
    RetryAttemptFailed, RetryExhausted, RetryPlugin, RetryPolicy, RetryReady, RetryScheduled,
    RetrySet, RetryState,
};
pub use schedule::JobSet;
pub use task_plugin::{
    BlockingTaskAttempt, BlockingTaskError, BlockingTaskFailed, BlockingTaskPlugin,
    BlockingTaskRunning, BlockingTaskSpawned, CancelBlockingGroup, CancellationGroup,
};
pub use vmux_ecs::JobWake;

mod async_task;
pub mod blocking;
mod git;
mod handle;
mod lease;
mod platform;
pub mod process {
    pub use crate::platform::{
        BoundedOutput, BoundedProcess, BoundedProcessOptions, Descriptors, GIT_ISOLATED_ENV_VARS,
        GitEnv, OwnedProcessGroup, OwnedProcessGroupIo, ProcessError, ProcessGroup, Reaper,
    };
}
mod retry;
mod schedule;
mod task_plugin;

#[vmux_ecs::plugin(
    requires(TimePlugin, OperationPlugin, schedule::JobSchedulePlugin),
    resources(BlockingRuntime)
)]
pub struct JobsPlugin;

#[derive(Component)]
pub struct Capture;
