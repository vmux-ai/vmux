use std::ffi::c_void;

use crate::qr::{QrClosedCallback, QrPermissionCallback, QrPermissionResolved, QrScannerCopy};

#[derive(Clone, Copy, Default)]
pub(crate) struct QrScannerHost(());

impl QrScannerHost {
    pub(crate) fn detect_unavailable(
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

    #[allow(clippy::missing_safety_doc)]
    pub(crate) unsafe fn install_root(&mut self, _raw_ui_view_controller: *mut c_void) {}

    pub(crate) fn start_scan(
        &mut self,
        _ticket_id: u64,
        permitted: bool,
        copy: QrScannerCopy,
        _on_permission: QrPermissionCallback,
        _on_closed: QrClosedCallback,
    ) -> Result<(), String> {
        Err(if permitted {
            copy.unsupported
        } else {
            copy.camera_unavailable
        })
    }

    pub(crate) fn resolve_permission(
        &mut self,
        resolved: QrPermissionResolved,
        _on_closed: QrClosedCallback,
    ) -> Result<(), String> {
        let _ = (
            resolved.ticket_id,
            resolved.root_generation,
            resolved.granted,
            resolved.copy,
        );
        Ok(())
    }

    pub(crate) fn finish_session(
        &mut self,
        _ticket_id: u64,
        _root_generation: u64,
        _dismiss: bool,
    ) -> bool {
        true
    }

    pub(crate) fn cancel_active(&mut self) {}
}
