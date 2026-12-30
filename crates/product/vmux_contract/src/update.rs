use bevy_ecs::prelude::Component;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateStage {
    #[default]
    Idle,
    Downloading,
    Installing,
    Ready,
}

#[derive(Component, Default, Clone, PartialEq, Eq, Debug)]
pub struct UpdateState {
    pub stage: UpdateStage,
    pub version: String,
    pub downloaded: u64,
    pub total: u64,
}
