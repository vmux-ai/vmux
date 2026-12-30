use std::time::Instant;

use bevy_ecs::prelude::{Component, Entity, EntityEvent, Event, Message};

pub use vmux_manifest::BrowserOpenRequest;
#[cfg(feature = "host")]
pub use vmux_page::webview::SensitiveUrl;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InfrastructureWebview;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetiredInfrastructureWebview(pub Entity);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopupWebview;

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PopupBounds {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl TryFrom<(f32, f32, f32, f32)> for PopupBounds {
    type Error = ();

    fn try_from((left, top, width, height): (f32, f32, f32, f32)) -> Result<Self, Self::Error> {
        if !left.is_finite()
            || !top.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
        {
            return Err(());
        }
        Ok(Self {
            left,
            top,
            width,
            height,
        })
    }
}

#[derive(EntityEvent, Clone, Copy)]
pub struct PopupHideRequest {
    #[event_target]
    pub webview: Entity,
}

#[derive(EntityEvent, Clone)]
pub struct PopupScriptRequest {
    #[event_target]
    pub webview: Entity,
    pub script: String,
}

#[derive(Message, Clone, Copy, Debug)]
pub struct WebviewLoadCompleted {
    pub at: Instant,
    pub webview: Entity,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct SensitivePaneMask;

#[derive(Message, Clone)]
pub struct BrowserSnapshotRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub webview: Option<Entity>,
}

#[derive(Message, Clone)]
pub struct BrowserSnapshotResponse {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone)]
pub struct NavigationSnapshotReply {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone)]
pub struct BrowserScrollRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub to: Option<String>,
    pub delta: Option<i32>,
    pub reference: Option<u32>,
}

#[derive(Message, Clone)]
pub struct BrowserScrollResponse {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone)]
pub struct BrowserClickRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub reference: u32,
}

#[derive(Message, Clone)]
pub struct BrowserFillRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub reference: u32,
    pub value: String,
    pub submit: bool,
}

#[derive(Message, Clone)]
pub struct BrowserPressKeyRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub key: String,
    pub reference: Option<u32>,
}

#[derive(Message, Clone)]
pub struct BrowserHoverRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub reference: u32,
}

#[derive(Message, Clone)]
pub struct BrowserSelectRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub reference: u32,
    pub value: String,
}

#[derive(Message, Clone)]
pub struct BrowserInteractResponse {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone)]
pub struct BrowserWaitForRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub text: Option<String>,
    pub timeout_ms: u32,
}

#[derive(Message, Clone)]
pub struct BrowserWaitForResponse {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone)]
pub struct BrowserConsoleMessagesRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub level: Option<String>,
    pub clear: bool,
}

#[derive(Message, Clone)]
pub struct ConsoleMessagesReply {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone)]
pub struct BrowserNetworkRequestsRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub resource_type: Option<String>,
    pub failed_only: bool,
    pub clear: bool,
}

#[derive(Message, Clone)]
pub struct NetworkRequestsReply {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone)]
pub struct BrowserEvaluateRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub expression: String,
}

#[derive(Message, Clone)]
pub struct BrowserEvaluateResponse {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct BrowserSource {
    pub entity: Entity,
    pub id: String,
    pub auth_pending: bool,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrowserAuthTarget {
    pub source: Entity,
}

#[derive(Event, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrowserAuthDismissed {
    pub view: Entity,
}
