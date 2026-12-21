use std::ffi::c_void;

use objc2::MainThreadMarker;
use objc2::rc::{Retained, Weak};
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeVideo};
use objc2_ui_kit::UIViewController;

use crate::qr::{QrResultCallback, QrScannerCopy};

use capture::{CaptureFlow, PermissionFlow};
use controller::{ScannerController, ScannerHost};

mod capture;
mod controller;

pub struct QrScannerHost(());

impl QrScannerHost {
    pub fn detect_unavailable(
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
    pub unsafe fn install_root_controller(
        raw_ui_view_controller: *mut c_void,
        on_result: QrResultCallback,
    ) {
        let controller: *mut UIViewController = raw_ui_view_controller.cast();
        let root_controller =
            unsafe { Retained::retain(controller) }.map(|retained| Weak::from_retained(&retained));
        let displaced = ScannerHost::with_mut(|host| {
            host.bump_root_generation();
            host.root_controller = root_controller;
            host.active = None;
            host.requesting = None;
            host.on_result = Some(on_result);
            host.controller.take()
        });
        if let Some(previous) = displaced {
            ScannerController::stop_capture(&previous);
            previous.dismissViewControllerAnimated_completion(false, None);
        }
    }

    pub fn start_scan(ticket_id: u64, permitted: bool, copy: QrScannerCopy) -> Result<(), String> {
        if !permitted {
            return Err(copy.camera_unavailable);
        }
        let (busy, root_generation) = ScannerHost::with(|host| {
            (
                host.active.is_some() || host.requesting.is_some(),
                host.root_generation,
            )
        });
        if busy {
            return Err(copy.unavailable);
        }
        let marker = MainThreadMarker::new()
            .ok_or_else(|| "QR scanner must be opened from the main thread.".to_string())?;
        let media_type =
            unsafe { AVMediaTypeVideo }.ok_or_else(|| copy.camera_unavailable.clone())?;
        let flow = CaptureFlow {
            ticket_id,
            root_generation,
            copy,
        };
        match unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) } {
            AVAuthorizationStatus::Authorized => flow.present(marker),
            AVAuthorizationStatus::Denied | AVAuthorizationStatus::Restricted => {
                flow.present_denied(marker)
            }
            _ => PermissionFlow(flow).request(media_type),
        }
    }

    pub fn cancel_active() {
        let displaced = ScannerHost::with_mut(|host| {
            host.active = None;
            host.requesting = None;
            host.controller.take()
        });
        if let Some(previous) = displaced {
            ScannerController::stop_capture(&previous);
            previous.dismissViewControllerAnimated_completion(true, None);
        }
    }
}
