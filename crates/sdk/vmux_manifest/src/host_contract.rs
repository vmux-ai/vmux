use std::time::Instant;

use bevy_ecs::prelude::{Component, Entity, EntityEvent, Message, SystemSet};
use vmux_api::command_bar::{CommandBarOpenEvent, CommandBarPicker, CommandBarResultItem, OpenId};
use vmux_api::open_target::OpenTarget;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectiveStartupUrl(pub String);

#[derive(Message, Clone, Debug)]
pub struct BrowserOpenRequest {
    pub source: Entity,
    pub url: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandBar;

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct CommandBarNativeSize {
    pub width: f32,
    pub height: f32,
    pub shell_left: f32,
    pub shell_top: f32,
    pub shell_width: f32,
    pub shell_height: f32,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandBarPanelActive;

#[derive(Component)]
pub struct PendingCommandBarReveal {
    pub frames: u8,
    pub open_id: OpenId,
    pub payload: Option<CommandBarOpenEvent>,
    pub started_at: Option<Instant>,
    pub last_retry: Option<Instant>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandBarNativeOverlay;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandBarWindowed;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandBarEmitReady;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandBarPanelFocused;

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandBarFocusRequested {
    #[event_target]
    pub target: Entity,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandBarVisitedUrl {
    pub url: String,
    pub title: String,
    pub visit_count: u32,
    pub last_visited_at: i64,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandBarSet {
    Prewarm,
    ReadIntents,
    Open,
    Dismiss,
    Reveal,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct HostsLauncher;

#[derive(Component, Clone, Copy, Debug)]
pub struct RendersLauncherPanel;

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct LauncherDismissRequest;

#[derive(Message, Clone, Copy, Debug)]
pub struct RestoreKeyboardToStack {
    pub stack: Entity,
}

#[derive(Message, Clone, Debug)]
pub struct ContributedCommandChosen {
    pub id: String,
    pub stack: Option<Entity>,
    pub pane: Option<Entity>,
}

#[derive(Component, Clone, Copy, Debug)]
#[component(storage = "SparseSet")]
pub struct OverlayShownInline;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandBarContribution {
    pub row: CommandBarResultItem,
    pub title_message_id: String,
    pub subtitle_message_id: String,
    pub query_prefix: String,
    pub value: String,
    pub keywords: Vec<String>,
    pub rank: i32,
    pub close: bool,
    pub picker: Option<CommandBarPicker>,
    pub numbered: bool,
    pub preferred: bool,
    pub pre_filtered: bool,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct ContributionActivated {
    #[event_target]
    pub target: Entity,
    pub webview: Entity,
    pub query: String,
    pub open: Option<OpenTarget>,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct CommandBarQueryChanged {
    #[event_target]
    pub target: Entity,
    pub open_id: OpenId,
    pub query: String,
    pub start: bool,
    pub open: Option<OpenTarget>,
    pub picker: Option<CommandBarPicker>,
    pub numbered: bool,
}
