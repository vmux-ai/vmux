use bevy_ecs::prelude::*;
use vmux_ecs::OperationPlugin;
use vmux_ecs::time::TimePlugin;

pub use async_task::{
    AsyncTaskCompleted, AsyncTaskError, AsyncTaskFailed, AsyncTaskPlugin, AsyncTaskSet,
    PendingAsyncTask, RunningAsyncTask,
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
    CancelWorkerGroup, CancellationGroup, WorkerTaskAttempt, WorkerTaskError, WorkerTaskFailed,
    WorkerTaskPlugin, WorkerTaskRunning, WorkerTaskSpawned,
};
pub use vmux_ecs::JobWake;
pub use worker::{
    CancelToken, Lane, SpawnError, WorkerPool, WorkerPools, WorkerRuntime, WorkerTask,
};

mod async_task;
mod git;
mod handle;
mod lease;
mod platform;
pub mod worker;
pub mod process {
    pub use crate::platform::{
        BoundedOutput, BoundedProcess, BoundedProcessOptions, Descriptors, GIT_ISOLATED_ENV_VARS,
        GitEnv, OwnedProcessGroup, OwnedProcessGroupIo, ProcessAlive, ProcessError, ProcessGroup,
        Reaper,
    };
}
mod retry;
mod schedule;
mod task_plugin;

#[vmux_ecs::plugin(
    requires(TimePlugin, OperationPlugin, schedule::JobSchedulePlugin),
    resources(WorkerRuntime)
)]
pub struct JobsPlugin;

#[derive(Component)]
pub struct Capture;
