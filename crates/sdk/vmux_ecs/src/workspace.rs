use bevy_ecs::prelude::{Component, ReflectComponent};
#[cfg(feature = "contracts")]
use bevy_ecs::prelude::{Entity, EntityEvent, Event};
use bevy_reflect::Reflect;
#[cfg(feature = "contracts")]
use std::path::PathBuf;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_ecs::workspace"]
pub enum WorkspaceKind {
    #[default]
    Editor,
    Knowledge,
}

#[crate::system_set]
pub enum LayoutStartupSet {
    Window,
    Store,
    DefaultTab,
    Post,
}

#[crate::system_set]
pub struct TabCommandSet;

#[crate::system_set]
pub struct StackCommandSet;

#[crate::system_set]
pub struct ComputeFocusSet;

#[cfg(feature = "contracts")]
#[derive(Event, Clone, Copy)]
pub struct ProjectContextOpenRequest {
    pub force_new: bool,
    pub open: Option<vmux_api::open_target::OpenTarget>,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
#[cfg_attr(feature = "store", require(crate::store::Save))]
pub struct TabWorkspace {
    pub project_dir: String,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::tab"]
#[cfg_attr(feature = "store", require(crate::store::Save))]
pub struct TabWorktree {
    pub repo_root: String,
    #[reflect(default)]
    pub checkout_dir: String,
    pub branch: String,
    pub base_ref: String,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct TabWorktreeUnavailable {
    pub message: String,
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
