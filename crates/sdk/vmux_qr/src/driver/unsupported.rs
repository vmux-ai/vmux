use std::ffi::c_void;

use crate::{QrResultCallback, QrScannerCopy};

pub struct QrScannerHost;

impl QrScannerHost {
    pub fn detect_unavailable(
        permitted: bool,
        camera_unavailable: &str,
        unsupported: &str,
    ) -> Option<String> {
        if !permitted {
            return Some(camera_unavailable.to_string());
        }
        Some(unsupported.to_string())
    }

    #[allow(clippy::missing_safety_doc)]
    pub unsafe fn install_root_controller(
        _raw_ui_view_controller: *mut c_void,
        _on_result: QrResultCallback,
    ) {
    }

    pub fn start_scan(_ticket_id: u64, permitted: bool, copy: QrScannerCopy) -> Result<(), String> {
        if !permitted {
            return Err(copy.camera_unavailable);
        }
        Err(copy.unsupported)
    }

    pub fn cancel_scan(_ticket_id: u64) {}

    pub fn cancel_active() {}
}
