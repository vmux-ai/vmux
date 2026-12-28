use std::path::PathBuf;

#[cfg(feature = "ui")]
use crate::event::TerminalUiState;
use crate::{HandlesPaneFontZoom, HandlesPaneRestart};
use bevy_ecs::prelude::{Component, Entity, Message, ReflectComponent};
use bevy_reflect::Reflect;
use serde::{Deserialize, Serialize};
use vmux_ecs::PageMetadata;
#[cfg(feature = "ui")]
use vmux_ecs::UiState;

#[cfg(feature = "ui")]
pub type TerminalUiStateUpdates = UiState<TerminalUiState>;

#[derive(Component)]
#[require(HandlesPaneFontZoom, HandlesPaneRestart)]
#[cfg_attr(feature = "ui", require(TerminalUiStateUpdates))]
pub struct Terminal;

#[derive(Component)]
pub struct ProcessExited;

pub type PtyExited = ProcessExited;

#[derive(Component, Debug, Clone, Reflect, Serialize, Deserialize)]
#[reflect(Component)]
#[type_path = "vmux_ecs::terminal"]
pub struct TerminalLaunch {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: Vec<(String, String)>,
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_ecs::terminal"]
pub struct SavedTerminalProcess {
    pub process_id: String,
}

#[derive(Debug, Clone, Copy)]
pub enum TerminalSpawnTarget {
    Stack(Entity),
    NewStackInPane(Entity),
    Detached,
}

#[derive(Message, Debug, Clone)]
pub struct TerminalSpawnRequest {
    pub cwd: Option<PathBuf>,
    pub target: TerminalSpawnTarget,
    pub metadata: Option<PageMetadata>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_launch_plain_construction() {
        let launch = TerminalLaunch {
            command: "/bin/zsh".to_string(),
            args: vec![],
            cwd: "/tmp".to_string(),
            env: vec![],
        };
        assert!(launch.args.is_empty());
    }
}
