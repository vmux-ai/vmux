use std::ffi::c_void;

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{Bool, ProtocolObject};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureDevice, AVCaptureDeviceInput, AVCaptureMetadataOutput,
    AVCaptureSession, AVCaptureVideoPreviewLayer, AVLayerVideoGravityResizeAspectFill, AVMediaType,
    AVMediaTypeVideo, AVMetadataObjectTypeQRCode,
};
use objc2_foundation::NSArray;
use objc2_ui_kit::{UIModalPresentationStyle, UIViewController};

use super::controller::{Capture, ScannerHost, new_controller, report, stop_capture};
use crate::{QrResultCallback, QrScanResult, QrScannerCopy};

pub struct QrScannerHost;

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
        let generation = ScannerHost::next_root_generation();
        let controller: *mut UIViewController = raw_ui_view_controller.cast();
        let root_controller =
            unsafe { Retained::retain(controller) }.map(|retained| Weak::from_retained(&retained));
        let displaced = ScannerHost::with_mut(|host| {
            host.root_controller = root_controller;
            host.root_generation = generation;
            host.active = None;
            host.requesting = None;
            host.on_result = Some(on_result);
            host.controller.take()
        });
        if let Some(previous) = displaced {
            stop_capture(&previous);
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
            return Ok(());
        }
        let marker = MainThreadMarker::new()
            .ok_or_else(|| "QR scanner must be opened from the main thread.".to_string())?;
        let media_type =
            unsafe { AVMediaTypeVideo }.ok_or_else(|| copy.camera_unavailable.clone())?;

        match unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) } {
            AVAuthorizationStatus::Authorized => present(marker, ticket_id, root_generation, copy),
            AVAuthorizationStatus::Denied | AVAuthorizationStatus::Restricted => {
                present_denied(marker, ticket_id, root_generation, copy)
            }
            _ => request_permission(media_type, ticket_id, root_generation, copy),
        }
    }

    pub fn cancel_scan(ticket_id: u64) {
        let displaced = ScannerHost::with_mut(|host| {
            if host.requesting == Some(ticket_id) {
                host.requesting = None;
            }
            if host.active == Some(ticket_id) {
                host.active = None;
                return host.controller.take();
            }
            None
        });
        if let Some(previous) = displaced {
            stop_capture(&previous);
            previous.dismissViewControllerAnimated_completion(true, None);
        }
    }

    pub fn cancel_active() {
        let displaced = ScannerHost::with_mut(|host| {
            host.active = None;
            host.requesting = None;
            host.controller.take()
        });
        if let Some(previous) = displaced {
            stop_capture(&previous);
            previous.dismissViewControllerAnimated_completion(true, None);
        }
    }
}

fn request_permission(
    media_type: &'static AVMediaType,
    ticket_id: u64,
    root_generation: u64,
    copy: QrScannerCopy,
) -> Result<(), String> {
    ScannerHost::with_mut(|host| host.requesting = Some(ticket_id));
    let handler = RcBlock::new(move |granted: Bool| {
        let copy = copy.clone();
        DispatchQueue::main().exec_async(move || {
            let current = ScannerHost::with_mut(|host| {
                if host.requesting != Some(ticket_id) || host.root_generation != root_generation {
                    return false;
                }
                host.requesting = None;
                true
            });
            if !current {
                return;
            }
            let Some(marker) = MainThreadMarker::new() else {
                return;
            };
            let outcome = if granted.as_bool() {
                present(marker, ticket_id, root_generation, copy)
            } else {
                present_denied(marker, ticket_id, root_generation, copy)
            };
            if let Err(message) = outcome {
                report(QrScanResult::error(ticket_id, message));
            }
        });
    });
    unsafe {
        AVCaptureDevice::requestAccessForMediaType_completionHandler(media_type, &handler);
    }
    Ok(())
}

fn present_denied(
    marker: MainThreadMarker,
    ticket_id: u64,
    root_generation: u64,
    copy: QrScannerCopy,
) -> Result<(), String> {
    let root = current_root(root_generation, &copy.unavailable)?;
    let message = copy.denied_message();
    let controller = new_controller(marker, ticket_id, root_generation, None, &message, &copy);
    controller.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
    ScannerHost::with_mut(|host| {
        host.active = Some(ticket_id);
        host.controller = Some(controller.clone());
    });
    root.presentViewController_animated_completion(&controller, true, None);
    Ok(())
}

fn present(
    marker: MainThreadMarker,
    ticket_id: u64,
    root_generation: u64,
    copy: QrScannerCopy,
) -> Result<(), String> {
    let root = current_root(root_generation, &copy.unavailable)?;
    let media_type = unsafe { AVMediaTypeVideo }.ok_or_else(|| copy.camera_unavailable.clone())?;
    let device = unsafe { AVCaptureDevice::defaultDeviceWithMediaType(media_type) }
        .ok_or_else(|| copy.camera_unavailable.clone())?;
    let input = unsafe { AVCaptureDeviceInput::deviceInputWithDevice_error(&device) }
        .map_err(|error| copy.format_camera_failed(&error.to_string()))?;
    let session = unsafe { AVCaptureSession::new() };
    if !unsafe { session.canAddInput(&input) } {
        return Err(copy.camera_input_unavailable);
    }
    unsafe { session.addInput(&input) };
    let output = unsafe { AVCaptureMetadataOutput::new() };
    if !unsafe { session.canAddOutput(&output) } {
        return Err(copy.unsupported_device);
    }
    unsafe { session.addOutput(&output) };
    let supports_qr = unsafe {
        output
            .availableMetadataObjectTypes()
            .containsObject(AVMetadataObjectTypeQRCode)
    };
    if !supports_qr {
        return Err(copy.unsupported_device);
    }
    let preview = unsafe { AVCaptureVideoPreviewLayer::layerWithSession(&session) };
    if let Some(gravity) = unsafe { AVLayerVideoGravityResizeAspectFill } {
        unsafe { preview.setVideoGravity(gravity) };
    }
    let controller = new_controller(
        marker,
        ticket_id,
        root_generation,
        Some(Capture {
            session: session.clone(),
            preview,
        }),
        &copy.title,
        &copy,
    );
    unsafe {
        output.setMetadataObjectsDelegate_queue(
            Some(ProtocolObject::from_ref(&*controller)),
            Some(DispatchQueue::main()),
        );
        let types = NSArray::from_slice(&[AVMetadataObjectTypeQRCode]);
        output.setMetadataObjectTypes(Some(&types));
        session.startRunning();
    }
    controller.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
    ScannerHost::with_mut(|host| {
        host.active = Some(ticket_id);
        host.controller = Some(controller.clone());
    });
    root.presentViewController_animated_completion(&controller, true, None);
    Ok(())
}

fn current_root(
    root_generation: u64,
    unavailable: &str,
) -> Result<Retained<UIViewController>, String> {
    ScannerHost::with(|host| {
        if host.root_generation != root_generation {
            return None;
        }
        host.root_controller.as_ref()?.load()
    })
    .ok_or_else(|| unavailable.to_string())
}
