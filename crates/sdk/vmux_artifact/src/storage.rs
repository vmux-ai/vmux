#[cfg(feature = "jobs")]
use bevy_ecs::prelude::{Entity, Has, With, Without};

#[cfg(feature = "jobs")]
pub mod activation;
pub mod archive;
pub mod download;
#[cfg(feature = "jobs")]
pub mod install;
pub mod store;
#[cfg(feature = "jobs")]
pub mod temporary;

#[cfg(feature = "jobs")]
pub(crate) type PendingJobData<In> = (
    Entity,
    &'static In,
    &'static vmux_ecs::OperationState,
    Option<&'static vmux_ecs::OperationPolicy>,
    Has<vmux_ecs::OperationAdmitted>,
);

#[cfg(feature = "jobs")]
pub(crate) type PendingJobFilter<Out> = (
    With<vmux_ecs::Operation>,
    Without<vmux_job::BlockingTaskRunning<Out>>,
);

#[cfg(feature = "jobs")]
pub(crate) type CleanupJobData = (Entity, &'static vmux_ecs::OperationState);

#[cfg(feature = "jobs")]
pub(crate) type CleanupJobFilter<In> = (With<vmux_ecs::Operation>, With<In>);
