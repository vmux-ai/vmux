use bevy_ecs::prelude::{Component, Entity, Event, Message};

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct SensitivePaneMask;

pub struct SensitiveUrl<'a>(pub &'a str);

impl SensitiveUrl<'_> {
    pub fn is_sensitive(&self) -> bool {
        let lower = self.0.trim().to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return false;
        }
        const PATTERNS: [&str; 16] = [
            "bank",
            "billing",
            "checkout",
            "stripe.com",
            "paypal.com",
            "wise.com",
            "revolut.com",
            "chase.com",
            "americanexpress.com",
            "coinbase.com",
            "fidelity.com",
            "vanguard.com",
            "schwab.com",
            "/invoices",
            "/payment",
            "/transfer",
        ];
        PATTERNS.iter().any(|pattern| lower.contains(pattern))
    }
}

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
pub struct BrowserConsoleMessagesResponse {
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
pub struct BrowserNetworkRequestsResponse {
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

#[derive(Message, Clone, Debug)]
pub struct BrowserOpenRequest {
    pub source: Entity,
    pub url: String,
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
