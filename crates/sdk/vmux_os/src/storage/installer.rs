#[cfg(feature = "installer-jobs")]
use bevy_ecs::prelude::{Component, Entity, Has, With, Without};
#[cfg(feature = "installer-jobs")]
use bevy_ecs::query::{QueryData, QueryFilter};
#[cfg(feature = "installer-jobs")]
use vmux_ecs::{Operation, OperationAdmitted, OperationPolicy, OperationState};
#[cfg(feature = "installer-jobs")]
use vmux_job::BlockingTaskRunning;

#[cfg(feature = "installer-jobs")]
pub mod activation;
pub mod archive;
pub mod download;
#[cfg(feature = "installer-jobs")]
pub mod install;
pub mod store;
#[cfg(feature = "installer-jobs")]
pub mod temporary;

#[cfg(feature = "installer-jobs")]
#[derive(QueryData)]
pub(crate) struct PendingJobData<In: Component> {
    pub(crate) entity: Entity,
    pub(crate) job: &'static In,
    pub(crate) state: &'static OperationState,
    pub(crate) policy: Option<&'static OperationPolicy>,
    pub(crate) admitted: Has<OperationAdmitted>,
}

#[cfg(feature = "installer-jobs")]
#[derive(QueryFilter)]
pub(crate) struct PendingJobFilter<Out: Component> {
    _operation: With<Operation>,
    _not_running: Without<BlockingTaskRunning<Out>>,
}
