use bevy_ecs::prelude::{Component, Entity, Message};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageOpenId(pub [u8; 16]);

impl Default for PageOpenId {
    fn default() -> Self {
        Self::new()
    }
}

impl PageOpenId {
    pub fn new() -> Self {
        Self(*uuid::Uuid::new_v4().as_bytes())
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageNavigation(PageOpenId);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct PageTransition;

impl PageNavigation {
    pub fn new(id: PageOpenId) -> Self {
        Self(id)
    }
}

#[derive(Clone, Copy)]
pub struct PageNavigationOps(pub PageNavigation);

impl PageNavigationOps {
    pub fn matches(self, id: PageOpenId) -> bool {
        self.0.0 == id
    }

    pub fn id(self) -> PageOpenId {
        self.0.0
    }
}

#[derive(Clone, Debug)]
pub enum PageOpenTarget {
    ActiveStack,
    NewStack,
    Stack(Entity),
    ContainingStack(Entity),
    ActiveStackInPane(Entity),
    NewStackInPane(Entity),
    SplitColumn {
        group: PageOpenId,
        index: usize,
        count: usize,
    },
}

#[derive(Message, Clone, Debug)]
pub struct PageOpenRequest {
    pub target: PageOpenTarget,
    pub url: String,
    pub request_id: Option<[u8; 16]>,
}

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

impl From<AgentPaneDirection> for vmux_api::open_target::PaneDirection {
    fn from(direction: AgentPaneDirection) -> Self {
        match direction {
            AgentPaneDirection::Top => vmux_api::open_target::PaneDirection::Top,
            AgentPaneDirection::Right => vmux_api::open_target::PaneDirection::Right,
            AgentPaneDirection::Bottom => vmux_api::open_target::PaneDirection::Bottom,
            AgentPaneDirection::Left => vmux_api::open_target::PaneDirection::Left,
        }
    }
}

#[vmux_api::agent]
pub struct AgentOpenBeside {
    #[serde(default)]
    pub anchor: Option<vmux_api::ProcessId>,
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

#[crate::system_set]
pub enum PageOpenSet {
    ResolveTarget,
    HandleKnownPages,
    Fallback,
    Respond,
}
