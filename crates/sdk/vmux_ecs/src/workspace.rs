#[cfg(feature = "contracts")]
use bevy_ecs::prelude::Event;
use bevy_ecs::prelude::{Component, ReflectComponent};
use bevy_reflect::Reflect;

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
