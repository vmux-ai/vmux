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
    bevy_ecs::prelude::Entity,
    &'static In,
    &'static vmux_ecs::OperationState,
    Option<&'static vmux_ecs::OperationPolicy>,
    bevy_ecs::prelude::Has<vmux_ecs::OperationAdmitted>,
);

#[cfg(feature = "jobs")]
pub(crate) type PendingJobFilter<Out> = (
    bevy_ecs::prelude::With<vmux_ecs::Operation>,
    bevy_ecs::prelude::Without<vmux_job::BlockingTaskRunning<Out>>,
);

#[cfg(feature = "jobs")]
pub(crate) type CleanupJobData = (bevy_ecs::prelude::Entity, &'static vmux_ecs::OperationState);

#[cfg(feature = "jobs")]
pub(crate) type CleanupJobFilter<In> = (
    bevy_ecs::prelude::With<vmux_ecs::Operation>,
    bevy_ecs::prelude::With<In>,
);
