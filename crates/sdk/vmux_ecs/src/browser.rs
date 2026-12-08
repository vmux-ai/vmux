use bevy_ecs::prelude::{Component, Entity, Message};

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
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
