use std::ffi::c_void;

use crate::qr::{QrResultCallback, QrScannerCopy};

pub struct QrScannerHost;

impl QrScannerHost {
    pub fn detect_unavailable(
        self,
        permitted: bool,
        camera_unavailable: &str,
        unsupported: &str,
    ) -> Option<String> {
        Some(
            if permitted {
                unsupported
            } else {
                camera_unavailable
            }
            .to_string(),
        )
    }

    #[allow(clippy::missing_safety_doc, dead_code)]
    pub unsafe fn install_root_controller(
        _raw_ui_view_controller: *mut c_void,
        _on_result: QrResultCallback,
    ) {
    }

    pub fn start_scan(
        self,
        _ticket_id: u64,
        permitted: bool,
        copy: QrScannerCopy,
    ) -> Result<(), String> {
        Err(if permitted {
            copy.unsupported
        } else {
            copy.camera_unavailable
        })
    }

    pub fn cancel_active(self) {}
}
