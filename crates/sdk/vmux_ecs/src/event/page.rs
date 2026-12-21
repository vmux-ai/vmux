#[cfg(host)]
pub use crate::component::{
    HandlesPaneFontZoom, HandlesPaneRestart, PaneFontZoomChange, PaneFontZoomRequest,
    PaneRestartRequest,
};

#[cfg(host)]
#[derive(bevy_ecs::prelude::Message, Clone, Debug, PartialEq, Eq)]
pub struct RecordVisitRequest {
    pub url: String,
    pub title: String,
}

#[cfg(host)]
#[derive(bevy_ecs::prelude::Message, Clone, Debug, PartialEq, Eq)]
pub struct HistoryOpenIntent {
    pub url: String,
    pub in_new_stack: bool,
}

#[cfg(host)]
#[derive(bevy_ecs::prelude::Event, Clone, Debug, PartialEq, Eq)]
pub struct DeepLinkReceived(pub vmux_api::deep_link::DeepLinkIntent);
