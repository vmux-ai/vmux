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

impl UpdateState {
    pub fn idle() -> Self {
        Self::default()
    }

    pub fn downloading(version: String, downloaded: u64, total: u64) -> Self {
        Self {
            stage: UpdateStage::Downloading,
            version,
            downloaded,
            total,
        }
    }

    pub fn installing(version: String) -> Self {
        Self {
            stage: UpdateStage::Installing,
            version,
            downloaded: 0,
            total: 0,
        }
    }

    pub fn ready(version: String) -> Self {
        Self {
            stage: UpdateStage::Ready,
            version,
            downloaded: 0,
            total: 0,
        }
    }
}
