use bevy_ecs::prelude::{Component, Entity, Message};
use vmux_api::ProcessId;
use vmux_api::open_target::PaneDirection;
pub use vmux_ecs::{PageOpenId, PageOpenRequest, PageOpenSet, PageOpenTarget, PageTransition};

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageNavigation(pub PageOpenId);

#[derive(Component, Clone, Debug)]
pub struct PageOpenTask {
    pub id: PageOpenId,
    pub stack: Entity,
    pub url: String,
    pub request_id: Option<[u8; 16]>,
}

#[derive(Component, Clone, Debug)]
#[component(storage = "SparseSet")]
pub struct PageOpenHandled;

#[derive(Component, Clone, Debug)]
#[component(storage = "SparseSet")]
pub struct PageOpenDeferred;

#[derive(Component, Clone, Debug)]
pub struct PageOpenError {
    pub message: String,
}

#[derive(Message, Clone, Debug)]
pub struct NewTabRequest {
    pub url: String,
    pub pending_prompt: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenPolicy {
    NewStack,
    ReplaceStartup,
    FocusExact,
    FocusReusable,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub url: Option<String>,
    pub policy: OpenPolicy,
}

#[vmux_api::contract(Copy, Eq)]
pub enum AgentPaneDirection {
    Top,
    Right,
    Bottom,
    Left,
}

impl From<AgentPaneDirection> for PaneDirection {
    fn from(direction: AgentPaneDirection) -> Self {
        match direction {
            AgentPaneDirection::Top => Self::Top,
            AgentPaneDirection::Right => Self::Right,
            AgentPaneDirection::Bottom => Self::Bottom,
            AgentPaneDirection::Left => Self::Left,
        }
    }
}

#[vmux_api::agent]
pub struct AgentOpenBeside {
    #[serde(default)]
    pub anchor: Option<ProcessId>,
    #[serde(default)]
    pub target: Option<String>,
    pub direction: Option<AgentPaneDirection>,
    pub url: String,
    pub focus: bool,
}

#[derive(Message, Clone, Debug)]
pub struct CefPageAttachRequest {
    pub stack: Entity,
    pub url: String,
    pub title: String,
    pub bg_color: Option<String>,
}
