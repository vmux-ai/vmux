use bevy_ecs::prelude::{Component, Message};
use serde::{Deserialize, Serialize};
use vmux_manifest::settings::SettingsSection;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Component)]
#[serde(default)]
pub struct RecordingSettings {
    pub output_dir: Option<String>,
}

impl SettingsSection for RecordingSettings {
    const KEY: Option<&'static str> = Some("recording");

    fn is_restricted_agent_path(path: &str) -> bool {
        path == "recording" || path.starts_with("recording.")
    }

    fn restricted_agent_update(&self, after: &Self) -> bool {
        self != after
    }
}

#[derive(Message, Clone)]
pub struct ScreenshotRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
}

#[derive(Clone)]
pub struct ScreenshotImage {
    pub path: String,
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Message, Clone)]
pub struct ScreenshotResponse {
    pub request_id: [u8; 16],
    pub result: Result<ScreenshotImage, String>,
}

#[derive(Message, Clone)]
pub struct RecordStartRequest {
    pub request_id: [u8; 16],
    pub gif: bool,
    pub max_secs: u32,
    pub pane: Option<String>,
    pub show_cursor: bool,
}

#[derive(Message, Clone)]
pub struct RecordStartResponse {
    pub request_id: [u8; 16],
    pub result: Result<u32, String>,
}

#[derive(Message, Clone)]
pub struct RecordStopRequest {
    pub request_id: [u8; 16],
    pub dir: Option<String>,
    pub name: Option<String>,
}

#[derive(Clone)]
pub struct RecordingInfo {
    pub mp4_path: String,
    pub gif_path: Option<String>,
    pub duration_ms: u64,
    pub bytes: u64,
    pub auto_stopped: bool,
}

#[derive(Message, Clone)]
pub struct RecordStopResponse {
    pub request_id: [u8; 16],
    pub result: Result<RecordingInfo, String>,
}
