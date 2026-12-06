use bevy_ecs::prelude::Component;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveWorkflowRun(pub Option<vmux_api::workflow::ActiveWorkflowRunRow>);
