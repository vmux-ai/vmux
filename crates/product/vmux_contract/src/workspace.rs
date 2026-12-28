#[cfg(feature = "contracts")]
use std::path::PathBuf;

use bevy_ecs::prelude::{Component, ReflectComponent};
#[cfg(feature = "contracts")]
use bevy_ecs::prelude::{Entity, EntityEvent, Event};
use bevy_reflect::Reflect;
#[cfg(feature = "contracts")]
use vmux_api::open_target::OpenTarget;
#[cfg(feature = "headless-host")]
pub use vmux_git::worktree::{TabWorkspace, TabWorktree, TabWorktreeUnavailable};

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_ecs::workspace"]
pub enum WorkspaceKind {
    #[default]
    Editor,
    Knowledge,
}

#[vmux_ecs::system_set]
pub enum LayoutStartupSet {
    Window,
    Store,
    DefaultTab,
    Post,
}

#[vmux_ecs::system_set]
pub struct TabCommandSet;

#[vmux_ecs::system_set]
pub struct StackCommandSet;

#[vmux_ecs::system_set]
pub struct ComputeFocusSet;

#[cfg(feature = "contracts")]
#[derive(Event, Clone, Copy)]
pub struct ProjectContextOpenRequest {
    pub force_new: bool,
    pub open: Option<OpenTarget>,
}

#[cfg(feature = "contracts")]
#[derive(EntityEvent, Clone, Debug)]
pub struct ScopeProjectionRequest {
    #[event_target]
    pub webview: Entity,
    pub cwd: Option<PathBuf>,
}

#[cfg(feature = "contracts")]
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectSessionActivity {
    pub session_id: String,
    pub cwd: PathBuf,
    pub ongoing: bool,
    pub stale: bool,
}
