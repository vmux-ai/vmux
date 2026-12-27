use bevy_ecs::prelude::{Event, Message};
use vmux_api::deep_link::DeepLinkIntent;

pub use crate::component::{
    HandlesPaneFontZoom, HandlesPaneRestart, PaneFontZoomChange, PaneFontZoomRequest,
    PaneRestartRequest,
};

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RecordVisitRequest {
    pub url: String,
    pub title: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct HistoryOpenIntent {
    pub url: String,
    pub in_new_stack: bool,
}

#[derive(Event, Clone, Debug, PartialEq, Eq)]
pub struct DeepLinkReceived(pub DeepLinkIntent);
