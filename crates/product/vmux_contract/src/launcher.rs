#[cfg(feature = "headless-host")]
use bevy_ecs::prelude::Entity;
use bevy_ecs::prelude::{Component, Message};
use vmux_api::session::{RemoteAgent, RemoteSession};
#[cfg(feature = "headless-host")]
pub use vmux_manifest::{CommandBarContribution, CommandBarQueryChanged, ContributionActivated};

#[derive(Component, Message, Clone, Default, PartialEq)]
pub struct Roster {
    pub sessions: Vec<RemoteSession>,
    pub agents: Vec<RemoteAgent>,
}

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct RepublishLauncher;

#[cfg(feature = "headless-host")]
#[derive(Component, Clone, Copy, Debug)]
pub struct StartInlineTransition {
    pub webview: Entity,
    pub navigation: Option<vmux_ecs::PageOpenId>,
}

#[cfg(feature = "headless-host")]
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct StartInlineTransitionView;

#[cfg(feature = "headless-host")]
#[derive(Message, Clone, Debug)]
pub struct ContributedCommandChosen {
    pub id: String,
    pub stack: Option<Entity>,
    pub pane: Option<Entity>,
}

#[cfg(feature = "headless-host")]
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct LauncherDismissRequest;

#[cfg(feature = "headless-host")]
#[derive(Component, Clone, Copy, Debug)]
pub struct HostsLauncher;

#[cfg(feature = "headless-host")]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkspaceSelectionState {
    #[default]
    Ready,
    Pending,
    Failed,
}

#[cfg(feature = "headless-host")]
#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(WorkspaceSelectionState)]
pub struct WorkspaceSelectionError(pub String);

#[cfg(feature = "headless-host")]
#[derive(Message, Clone, Copy, Debug)]
pub struct InlineTransitionRequested {
    pub stack: Entity,
    pub webview: Entity,
}

#[cfg(feature = "headless-host")]
#[derive(Component, Clone, Copy, Debug)]
pub struct RendersLauncherPanel;

#[cfg(feature = "headless-host")]
#[derive(Message, Clone, Copy, Debug)]
pub struct RestoreKeyboardToStack {
    pub stack: Entity,
}

#[cfg(feature = "headless-host")]
#[derive(Message, Clone, Copy, Debug)]
pub struct StackInPaneChosen {
    pub stack: Entity,
}
