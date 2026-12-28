use bevy_ecs::prelude::{Component, Entity, EntityEvent, Message};
use vmux_api::command_bar::{CommandBarPicker, CommandBarResultItem, OpenId};
use vmux_api::open_target::OpenTarget;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectiveStartupUrl(pub String);

#[derive(Message, Clone, Debug)]
pub struct BrowserOpenRequest {
    pub source: Entity,
    pub url: String,
}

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
