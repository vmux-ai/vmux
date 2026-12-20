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

#[cfg(host)]
#[derive(bevy_ecs::prelude::Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandlesPaneFontZoom;

#[cfg(host)]
#[derive(bevy_ecs::prelude::Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandlesPaneRestart;

#[cfg(host)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneFontZoomChange {
    Increase,
    Decrease,
    Reset,
}

#[cfg(host)]
#[derive(bevy_ecs::prelude::Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneFontZoomRequest {
    pub entity: bevy_ecs::prelude::Entity,
    pub change: PaneFontZoomChange,
}

#[cfg(host)]
#[derive(bevy_ecs::prelude::Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneRestartRequest {
    pub entity: bevy_ecs::prelude::Entity,
}
