use bevy_ecs::prelude::{Entity, Message};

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
pub struct BrowserNavigationSnapshotResponse {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone)]
pub struct BrowserScrollRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub to: Option<String>,
    pub delta: Option<i32>,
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
pub struct BrowserInteractResponse {
    pub request_id: [u8; 16],
    pub result: Result<String, String>,
}

#[derive(Message, Clone, Debug)]
pub struct BrowserOpenRequest {
    pub source: Entity,
    pub url: String,
}
