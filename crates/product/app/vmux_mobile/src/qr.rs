use std::ffi::c_void;
use std::sync::Arc;

use bevy_ecs::message::Message;

pub(crate) use crate::platform::QrScannerHost;

pub(crate) type QrPermissionCallback = Arc<dyn Fn(QrPermissionResolved) + Send + Sync>;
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

impl QrScannerCopy {
    #[cfg(target_os = "ios")]
    pub fn denied_message(&self) -> String {
        match (self.denied_title.is_empty(), self.denied_body.is_empty()) {
            (true, _) => self.denied_body.clone(),
            (false, true) => self.denied_title.clone(),
            (false, false) => format!("{}\n{}", self.denied_title, self.denied_body),
        }
    }

    #[cfg(target_os = "ios")]
    pub fn format_camera_failed(&self, error: &str) -> String {
        if self.camera_failed.contains("{error}") {
            self.camera_failed.replace("{error}", error)
        } else {
            format!("{}: {error}", self.camera_failed)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QrScanResult {
    pub ticket_id: u64,
    pub payload: Option<String>,
    pub error: Option<String>,
}

impl QrScanResult {
    #[cfg(any(target_os = "ios", test))]
    pub fn payload(ticket_id: u64, value: impl Into<String>) -> Self {
        Self {
            ticket_id,
            payload: Some(value.into()),
            error: None,
        }
    }

    #[cfg(any(target_os = "ios", test))]
    pub fn error(ticket_id: u64, message: impl Into<String>) -> Self {
        Self {
            ticket_id,
            payload: None,
            error: Some(message.into()),
        }
    }

    #[cfg(any(target_os = "ios", test))]
    pub fn canceled(ticket_id: u64) -> Self {
        Self {
            ticket_id,
            payload: None,
            error: None,
        }
    }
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

impl QrScannerSupport {
    pub fn detect_with_copy(permitted: bool, copy: &QrScannerCopy) -> Self {
        Self(QrScannerHost::detect_unavailable(
            permitted,
            &copy.camera_unavailable,
            &copy.unsupported,
        ))
    }
}
