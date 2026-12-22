use bevy_ecs::prelude::Component;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    Materialize,
    Resolve,
    #[default]
    Ready,
    Failed,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub phase: Phase,
    pub loaded: Option<u64>,
    pub dirty: Option<u64>,
    pub saving: Option<u64>,
    pub error: Option<String>,
}
