use std::ffi::c_void;
#[cfg(target_os = "ios")]
use std::sync::Arc;

use bevy_ecs::message::Message;

#[cfg(target_os = "ios")]
pub(crate) type QrClosedCallback = Arc<dyn Fn(QrSessionClosed) + Send + Sync>;

#[derive(Clone, Copy)]
pub(crate) struct RawRootController(pub(crate) *mut c_void);

unsafe impl Send for RawRootController {}

unsafe impl Sync for RawRootController {}

#[derive(Message, Clone, Copy)]
pub(crate) struct QrRootInstalled {
    pub(crate) controller: RawRootController,
}

#[derive(Message, Clone)]
pub(crate) struct QrPermissionResolved {
    pub(crate) ticket_id: u64,
    pub(crate) root_generation: u64,
    pub(crate) granted: bool,
    pub(crate) copy: QrScannerCopy,
}

#[derive(Message, Clone)]
pub(crate) struct QrSessionClosed {
    pub(crate) ticket_id: u64,
    pub(crate) root_generation: u64,
    pub(crate) dismiss: bool,
    pub(crate) result: QrScanResult,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrScannerCopy {
    pub title: String,
    pub cancel: String,
    pub denied_title: String,
    pub denied_body: String,
    pub open_settings: String,
    pub camera_unavailable: String,
    pub unsupported: String,
    pub unavailable: String,
    pub camera_input_unavailable: String,
    pub unsupported_device: String,
    pub session_error: String,
    pub camera_failed: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QrScanResult {
    pub ticket_id: u64,
    pub payload: Option<String>,
    pub error: Option<String>,
}

impl From<QrScanResult> for Option<Result<String, String>> {
    fn from(value: QrScanResult) -> Self {
        if let Some(payload) = value.payload {
            return Some(Ok(payload));
        }
        value.error.map(Err)
    }
}

pub struct QrScannerSupport(pub Option<String>);
