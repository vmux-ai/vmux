use std::ffi::c_void;

use objc2::rc::{Retained, Weak};
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeVideo};
use objc2_ui_kit::UIViewController;

use crate::qr::{QrClosedCallback, QrPermissionCallback, QrPermissionResolved, QrScannerCopy};

use capture::{CaptureFlow, PermissionFlow};
use controller::ScannerController;

mod capture;
mod controller;

#[derive(Default)]
pub(crate) struct QrScannerHost {
    pub(super) root_controller: Option<Weak<UIViewController>>,
    pub(super) root_generation: u64,
    pub(super) active: Option<u64>,
    pub(super) controller: Option<Retained<ScannerController>>,
    pub(super) requesting: Option<u64>,
}

impl QrScannerHost {
    pub(crate) fn detect_unavailable(
        permitted: bool,
        camera_unavailable: &str,
        _unsupported: &str,
    ) -> Option<String> {
        if !permitted {
            return Some(camera_unavailable.to_string());
        }
        let Some(media_type) = (unsafe { AVMediaTypeVideo }) else {
            return Some(camera_unavailable.to_string());
        };
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) };
        if matches!(
            status,
            AVAuthorizationStatus::Denied | AVAuthorizationStatus::Restricted
        ) {
            return None;
        }
        match unsafe { AVCaptureDevice::defaultDeviceWithMediaType(media_type) } {
            Some(_) => None,
            None => Some(camera_unavailable.to_string()),
        }
    }

    #[allow(clippy::missing_safety_doc)]
    pub(crate) unsafe fn install_root(&mut self, raw_ui_view_controller: *mut c_void) {
        let controller: *mut UIViewController = raw_ui_view_controller.cast();
        let root_controller =
            unsafe { Retained::retain(controller) }.map(|retained| Weak::from_retained(&retained));
        self.root_generation = self.root_generation.wrapping_add(1).max(1);
        self.root_controller = root_controller;
        self.active = None;
        self.requesting = None;
        if let Some(previous) = self.controller.take() {
            ScannerController::stop_capture(&previous);
            previous.dismissViewControllerAnimated_completion(false, None);
        }
    }

    pub(crate) fn start_scan(
        &mut self,
        ticket_id: u64,
        permitted: bool,
        copy: QrScannerCopy,
        on_permission: QrPermissionCallback,
        on_closed: QrClosedCallback,
    ) -> Result<(), String> {
        let flow = CaptureFlow {
            ticket_id,
            root_generation: self.root_generation,
            copy,
        };
        PermissionFlow(flow).begin(self, permitted, on_permission, on_closed)
    }

    pub(crate) fn resolve_permission(
        &mut self,
        resolved: QrPermissionResolved,
        on_closed: QrClosedCallback,
    ) -> Result<(), String> {
        PermissionFlow::resolve(self, resolved, on_closed)
    }

    pub(crate) fn finish_session(
        &mut self,
        ticket_id: u64,
        root_generation: u64,
        dismiss: bool,
    ) -> bool {
        if self.active != Some(ticket_id) {
            return false;
        }
        self.active = None;
        if let Some(controller) = self.controller.take()
            && dismiss
        {
            controller.stop_capture();
            controller.dismissViewControllerAnimated_completion(true, None);
        }
        self.root_generation == root_generation
    }

    pub(crate) fn cancel_active(&mut self) {
        self.active = None;
        self.requesting = None;
        if let Some(previous) = self.controller.take() {
            ScannerController::stop_capture(&previous);
            previous.dismissViewControllerAnimated_completion(true, None);
        }
    }
}
