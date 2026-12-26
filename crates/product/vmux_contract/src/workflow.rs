use bevy_ecs::prelude::Component;
use vmux_api::workflow::ActiveWorkflowRunRow;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveWorkflowRun(pub Option<ActiveWorkflowRunRow>);
