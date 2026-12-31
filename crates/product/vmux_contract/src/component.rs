use bevy_ecs::prelude::*;
use bevy_reflect::std_traits::ReflectDefault;
#[cfg(feature = "contracts")]
use vmux_api::protocol::AgentAttachment;
use vmux_ecs::BypassKeymap;

#[derive(Component, Clone, Debug)]
pub struct PendingPrompt(pub String);

#[cfg(feature = "contracts")]
#[derive(Component, Clone, Debug, Default)]
pub struct PendingPromptAttachments(pub Vec<AgentAttachment>);

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
pub struct Terminal;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[require(BypassKeymap)]
pub struct TuiWindow;

#[vmux_ecs::component(reflect = "vmux_history", default, copy)]
#[require(TransitionType)]
pub struct Visit;

#[vmux_ecs::component(reflect = "vmux_history", default, copy)]
pub struct Url;

#[vmux_ecs::component(reflect = "vmux_history", default, copy)]
pub struct VisitCount(pub u32);

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
pub struct BookmarkOrder(pub u32);

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
pub struct Bookmark;

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
pub struct Folder;

#[vmux_ecs::component(reflect = "vmux_history", copy)]
pub struct VisitedUrl(pub Entity);

impl Default for VisitedUrl {
    fn default() -> Self {
        Self(Entity::PLACEHOLDER)
    }
}

#[vmux_ecs::component(reflect = "vmux_history", default, copy)]
pub enum TransitionType {
    #[default]
    Link,
    Typed,
    Reload,
    BackForward,
    Redirect,
    Other,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalStartupUrl(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalStartupDir(pub Option<String>);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandlesPaneFontZoom;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandlesPaneRestart;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneFontZoomChange {
    Increase,
    Decrease,
    Reset,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneFontZoomRequest {
    pub entity: Entity,
    pub change: PaneFontZoomChange,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneRestartRequest {
    pub entity: Entity,
}
