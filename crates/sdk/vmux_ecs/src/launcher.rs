use bevy_ecs::prelude::{Component, Message};
#[cfg(all(host, feature = "headless-host"))]
use bevy_ecs::prelude::{Entity, EntityEvent};
use vmux_api::session::{RemoteAgent, RemoteSession};

#[derive(Component, Message, Clone, Default, PartialEq)]
pub struct Roster {
    pub sessions: Vec<RemoteSession>,
    pub agents: Vec<RemoteAgent>,
}

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct RepublishLauncher;

#[cfg(all(host, feature = "headless-host"))]
#[derive(Component, Clone, Copy, Debug)]
pub struct StartInlineTransition {
    pub webview: Entity,
    pub navigation: Option<crate::PageOpenId>,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct StartInlineTransitionView;

#[cfg(all(host, feature = "headless-host"))]
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandBarContribution {
    pub row: vmux_api::command_bar::CommandBarResultItem,
    pub title_message_id: String,
    pub subtitle_message_id: String,
    pub query_prefix: String,
    pub value: String,
    pub keywords: Vec<String>,
    pub rank: i32,
    pub close: bool,
    pub picker: Option<vmux_api::command_bar::CommandBarPicker>,
    pub numbered: bool,
    pub preferred: bool,
    pub pre_filtered: bool,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(EntityEvent, Clone, Debug)]
pub struct CommandBarContributionActivated {
    #[event_target]
    pub target: Entity,
    pub webview: Entity,
    pub query: String,
    pub open: Option<vmux_api::open_target::OpenTarget>,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(EntityEvent, Clone, Debug)]
pub struct CommandBarQueryChanged {
    #[event_target]
    pub target: Entity,
    pub open_id: vmux_api::command_bar::OpenId,
    pub query: String,
    pub start: bool,
    pub open: Option<vmux_api::open_target::OpenTarget>,
    pub picker: Option<vmux_api::command_bar::CommandBarPicker>,
    pub numbered: bool,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(Message, Clone, Debug)]
pub struct ContributedCommandChosen {
    pub id: String,
    pub stack: Option<Entity>,
    pub pane: Option<Entity>,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct LauncherDismissRequest;

#[cfg(all(host, feature = "headless-host"))]
#[derive(Component, Clone, Copy, Debug)]
pub struct HostsLauncher;

#[cfg(all(host, feature = "headless-host"))]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkspaceSelectionState {
    #[default]
    Ready,
    Pending,
    Failed,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(Clone, Copy)]
pub struct WorkspaceSelectionStateOps(pub WorkspaceSelectionState);

#[cfg(all(host, feature = "headless-host"))]
impl WorkspaceSelectionStateOps {
    pub fn blocks(self) -> bool {
        !matches!(self.0, WorkspaceSelectionState::Ready)
    }
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(WorkspaceSelectionState)]
pub struct WorkspaceSelectionError(pub String);

#[cfg(all(host, feature = "headless-host"))]
#[derive(Message, Clone, Copy, Debug)]
pub struct InlineTransitionRequested {
    pub stack: Entity,
    pub webview: Entity,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(Component, Clone, Copy, Debug)]
pub struct RendersLauncherPanel;

#[cfg(all(host, feature = "headless-host"))]
#[derive(Message, Clone, Copy, Debug)]
pub struct RestoreKeyboardToStack {
    pub stack: Entity,
}

#[cfg(all(host, feature = "headless-host"))]
#[derive(Message, Clone, Copy, Debug)]
pub struct StackInPaneChosen {
    pub stack: Entity,
}
