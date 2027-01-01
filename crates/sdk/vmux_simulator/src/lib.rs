#[cfg(feature = "host")]
use bevy_ecs::prelude::{Component, Entity, Message};
pub use event::{ClipboardOperation, HardwareButton, KeyModifiers, Touch, TouchPhase};
#[cfg(feature = "host")]
pub use host::{
    Axe, ButtonPressRequest, ClipboardRequest, ConsoleLogsToolRequest, ControlResponse,
    CoreSimulatorKeyboard, Device, HardwareButtonRequest, KeyPressRequest, RecordVideoRequest,
    Screenshot, ScreenshotRequest, ScreenshotResponse, SimulatorFocusSet, SimulatorInputSet,
    SimulatorPlugin, SoftwareKeyboardRequest, SwipeRequest, TapRequest, TypeTextRequest,
    UiConfigToolRequest, VisualDiffToolRequest,
};
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};
pub use url::{InvalidRoute, IosVersion, Route};

pub mod event;
pub mod url;

#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod storage;

#[cfg_attr(feature = "host", derive(Component), require(Snapshot))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub route: Route,
    pub open_logs: bool,
}

#[cfg_attr(feature = "host", derive(Component))]
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
)]
pub struct Snapshot {
    pub port: u16,
    pub status: String,
    pub error: String,
    pub capability: String,
    pub version: String,
    pub device_name: String,
    pub frame_width: u32,
    pub frame_height: u32,
    pub frame_stride: u32,
    pub recording: bool,
    pub last_recording_path: String,
    pub baseline_path: String,
    pub diff_ratio_bps: Option<u32>,
    pub diff_image_path: String,
    pub diff_status: String,
    pub logs_open: bool,
    pub logs_filter: String,
    pub console_logs: Vec<String>,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct TouchRequest {
    pub target: Entity,
    pub phase: TouchPhase,
    pub x: f32,
    pub y: f32,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct InputTextRequest {
    pub target: Entity,
    pub text: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputKeyRequest {
    pub target: Entity,
    pub code: u16,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputModifiedKeyRequest {
    pub target: Entity,
    pub code: u16,
    pub modifiers: KeyModifiers,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordToggleRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveBaselineRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisualDiffRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleLogsRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct LogsFilterRequest {
    pub target: Entity,
    pub query: String,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogsRefreshRequest {
    pub target: Entity,
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogsClearRequest {
    pub target: Entity,
}
